//! The registry as built, the paths and their overrides, the runtime that loads nothing until a
//! model runs, the states of the files of models and their imports, the cancelling of runs, and
//! the tensors made of pictures. None of these needs a library of ONNX Runtime, and none calls
//! `ort`; the one that would is ignored.
//!
//! None of these has run yet: they were written without a build (2026-11-27 and 11-28).

#![allow(
    clippy::float_cmp,
    reason = "the samples packed and unpacked are copies, which floats hold exactly to the bit"
)]

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clavilux_pixels::Plane;
use sha2::{Digest as _, Sha256};

use crate::paths::{library_name, Paths, IMPORTED};
use crate::registry::{Element, Kind, Layout, Registry, ANALYSIS_MODELS, GPU_RUNTIME};
use crate::runtime::{problem, Device, Runtime};
use crate::session::{entry_state, in_order, Cancel, Imported, State, Watcher};
use crate::tensor::{self, Input, Output, OutputData};
use crate::InferError;

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked GUESS were written without the tests having run.
// ---------------------------------------------------------------------------------------------

/// How long a watcher may take to see a cancel that was set (it looks every 10 ms). GUESS.
const WATCHER_SEES: Duration = Duration::from_secs(5);

/// How long a watcher that was stopped is given to show that it terminates nothing. GUESS.
const WATCHER_STOPPED: Duration = Duration::from_millis(50);

/// How far a resampled or letterboxed value may be from the one worked out by hand, relative to
/// the larger of the two (and to 1 below it). GUESS.
const CLOSE: f32 = 1e-5;

// ---------------------------------------------------------------------------------------------
// Helpers.
// ---------------------------------------------------------------------------------------------

/// The models of the photo tiers spec (§12.6), with their files that run and their licence
/// texts.
const MODELS: [(&str, &[&str], &[&str]); 10] = [
    (
        "blazeface_full",
        &["blaze_face_full_range.onnx"],
        &["LICENSE", "NOTICE", "MODEL_CARD.pdf"],
    ),
    (
        "face_mesh",
        &["face_landmarks_detector.onnx"],
        &["LICENSE", "NOTICE", "MODEL_CARD.pdf"],
    ),
    (
        "pose_full",
        &["pose_detector.onnx", "pose_landmarks_detector.onnx"],
        &["LICENSE", "NOTICE", "MODEL_CARD.pdf"],
    ),
    (
        "selfie_multiclass",
        &["selfie_multiclass_256x256.onnx"],
        &["LICENSE", "NOTICE", "MODEL_CARD.pdf"],
    ),
    (
        "migan",
        &["migan_pipeline_v2.onnx"],
        &["LICENSE", "LICENSE-WEIGHTS"],
    ),
    (
        "efficientsam_ti",
        &[
            "efficient_sam_vitt_encoder.onnx",
            "efficient_sam_vitt_decoder.onnx",
        ],
        &["LICENSE"],
    ),
    ("birefnet_lite", &["birefnet_lite.onnx"], &["LICENSE"]),
    (
        "modnet",
        &["modnet_photographic_portrait_matting.onnx"],
        &["LICENSE"],
    ),
    (
        "realesrgan_x4plus",
        &["realesrgan_x4plus.onnx"],
        &["LICENSE"],
    ),
    (
        "realesrgan_x2plus",
        &["realesrgan_x2plus.onnx"],
        &["LICENSE"],
    ),
];

/// The models that the author converts to ONNX himself.
const CONVERTED: [&str; 6] = [
    "blazeface_full",
    "face_mesh",
    "pose_full",
    "selfie_multiclass",
    "realesrgan_x4plus",
    "realesrgan_x2plus",
];

const MIRROR: &str = "https://github.com/Yueran-ML/agent-harness/releases/download/ai-models-1/";

/// The models of the first group that the author approved, downloaded and mirrored (2026-12-04):
/// every file of theirs, the licence texts among them, is pinned; no other entry is yet.
const PINNED: [&str; 6] = [
    "migan",
    "efficientsam_ti",
    "birefnet_lite",
    "modnet",
    "silero_vad",
    "vittrack",
];

/// The bytes of the file that run of the fake model: not a model, but of a known digest.
const MODEL_BYTES: &[u8] = b"the bytes of a fake model";

/// The bytes of the licence text of the fake model.
const LICENCE_BYTES: &[u8] = b"MIT";

fn sha256_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<String>>()
        .concat()
}

/// A registry of two models: `fake`, whose two files are pinned, and `loose`, whose are not.
fn fake_registry() -> Registry {
    let json = serde_json::json!({
        "version": 1,
        "mirror": "https://mirror.test/",
        "runtimes": [],
        "models": [
            {
                "id": "fake", "version": "2", "title": "Fake", "licence": "MIT", "memory": 1000,
                "files": [
                    {
                        "name": "fake.onnx", "size": MODEL_BYTES.len(),
                        "sha256": sha256_of(MODEL_BYTES), "urls": ["<mirror>fake-2-fake.onnx"],
                        "inputs": [{"name": "x", "type": "f32", "shape": [1, 3, -1, -1],
                                    "layout": "nchw", "range": [0, 1]}],
                        "outputs": [{"name": "y", "type": "f32", "shape": [1, 1, -1, -1]}]
                    },
                    {
                        "name": "LICENSE", "size": LICENCE_BYTES.len(),
                        "sha256": sha256_of(LICENCE_BYTES), "urls": ["<mirror>fake-2-LICENSE"],
                        "role": "licence"
                    }
                ]
            },
            {
                "id": "loose", "version": "1", "title": "Loose", "licence": "MIT",
                "files": [
                    {"name": "loose.onnx", "size": null, "sha256": null,
                     "urls": ["<mirror>loose-1-loose.onnx"]},
                    {"name": "LICENSE", "size": null, "sha256": null,
                     "urls": ["<mirror>loose-1-LICENSE"], "role": "licence"}
                ]
            }
        ]
    });
    Registry::parse(&json.to_string()).unwrap()
}

/// The paths of a data root `ai` in `dir`, and a CPU library that is not there.
fn paths_in(dir: &Path) -> Paths {
    Paths::new(
        dir.join("ai"),
        Some(dir.join("onnxruntime").join(library_name())),
    )
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap()
}

/// An environment of the variables `pairs`.
fn variables<'a>(pairs: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<OsString> + 'a {
    move |name: &str| {
        pairs
            .iter()
            .find(|(key, _)| *key == name)
            .map(|(_, value)| OsString::from(*value))
    }
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn plane<T: Copy>(width: u32, height: u32, data: Vec<T>) -> Plane<T> {
    Plane {
        width,
        height,
        data,
    }
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= CLOSE * a.abs().max(b.abs()).max(1.0)
}

// ---------------------------------------------------------------------------------------------
// The registry.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_registry_as_built_names_every_model_with_its_files_and_licence_texts() {
    let registry = Registry::builtin();
    // The video models (§8.2 of the video AI spec), whose purposes are all of video, are those
    // of `tests_video`.
    let photo_models = registry
        .models
        .iter()
        .filter(|entry| {
            entry
                .purpose
                .iter()
                .any(|purpose| !purpose.starts_with("video:"))
        })
        .count();
    assert_eq!(photo_models, MODELS.len());
    for (id, running, licences) in MODELS {
        let entry = registry.model(id).unwrap_or_else(|| panic!("{id}"));
        let names: Vec<&str> = entry
            .running_files()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, running, "{id}");
        let names: Vec<&str> = entry
            .licence_files()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(names, licences, "{id}");
        assert_ne!(entry.title, "", "{id}");
        assert_ne!(entry.licence, "", "{id}");
        assert_ne!(entry.purpose, [] as [String; 0], "{id}");
        assert!(entry.source.is_some(), "{id}");
        assert!(entry.memory.is_some_and(|bytes| bytes > 0), "{id}");
    }
}

#[test]
fn every_model_file_declares_its_inputs_and_outputs() {
    for entry in &Registry::builtin().models {
        for file in entry.running_files() {
            assert_ne!(file.inputs.len(), 0, "{} {}", entry.id, file.name);
            assert_ne!(file.outputs.len(), 0, "{} {}", entry.id, file.name);
        }
        for file in entry.licence_files() {
            assert_eq!(
                file.inputs.len() + file.outputs.len(),
                0,
                "{} {}",
                entry.id,
                file.name
            );
        }
    }
}

#[test]
fn the_inputs_of_the_registry_are_those_the_spec_assumes() {
    let registry = Registry::builtin();
    let input =
        |id: &str, file: &str| registry.model(id).unwrap().file(file).unwrap().inputs[0].clone();
    let face = input("blazeface_full", "blaze_face_full_range.onnx");
    assert_eq!(
        (face.element, face.shape, face.layout, face.range),
        (
            Element::F32,
            vec![1, 192, 192, 3],
            Some(Layout::Nhwc),
            Some([-1.0, 1.0])
        )
    );
    let fill = input("migan", "migan_pipeline_v2.onnx");
    assert_eq!(
        (fill.name.as_str(), fill.element, fill.layout),
        ("image", Element::U8, Some(Layout::Nchw))
    );
    let subject = input("birefnet_lite", "birefnet_lite.onnx");
    assert_eq!(
        (subject.name.as_str(), subject.shape),
        ("input_image", vec![1, 3, 1024, 1024])
    );
    let decoder = registry
        .model("efficientsam_ti")
        .unwrap()
        .file("efficient_sam_vitt_decoder.onnx")
        .unwrap();
    let names: Vec<&str> = decoder
        .inputs
        .iter()
        .map(|spec| spec.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "image_embeddings",
            "batched_point_coords",
            "batched_point_labels",
            "orig_im_size"
        ]
    );
    assert_eq!(decoder.inputs[3].element, Element::I64);
}

#[test]
fn every_file_is_fetched_from_the_mirror_first_and_those_of_the_first_group_alone_are_pinned() {
    let registry = Registry::builtin();
    assert_eq!(registry.mirror, MIRROR);
    for id in PINNED {
        assert!(registry.model(id).is_some(), "{id}");
    }
    for (_, entry) in registry.entries() {
        assert_ne!(entry.files.len(), 0, "{}", entry.id);
        let pinned = PINNED.contains(&entry.id.as_str());
        for file in &entry.files {
            let first = file.urls.first().unwrap_or_else(|| panic!("{}", file.name));
            let asset = format!("{MIRROR}{}-{}-{}", entry.id, entry.version, file.name);
            assert_eq!(*first, asset);
            if pinned {
                let what = format!("{} {}", entry.id, file.name);
                assert!(file.size.is_some_and(|size| size > 0), "{what}");
                assert_eq!(file.sha256.as_deref().map(str::len), Some(64), "{what}");
                // Where else a pinned file is fetched from is the revision that was checked.
                for url in file.urls.iter().skip(1) {
                    assert!(!url.contains("/resolve/main/"), "{what}: {url}");
                }
            } else {
                assert_eq!(
                    (file.size, file.sha256.as_deref()),
                    (None, None),
                    "{}",
                    file.name
                );
            }
        }
        assert_eq!(entry.pinned(), pinned, "{}", entry.id);
    }
}

#[test]
fn the_official_files_follow_the_mirror_where_they_are_published_on_a_host_that_is_fetched_from() {
    let registry = Registry::builtin();
    let second = |id: &str, file: &str| {
        registry
            .model(id)
            .unwrap()
            .file(file)
            .unwrap()
            .urls
            .get(1)
            .cloned()
    };
    assert_eq!(
        second("birefnet_lite", "birefnet_lite.onnx").as_deref(),
        Some(
            "https://huggingface.co/onnx-community/BiRefNet_lite-ONNX/resolve/\
             de15b22ba131738a16dff04aab8bdf8dc32e3ac1/onnx/model.onnx"
        )
    );
    assert_eq!(
        second("migan", "migan_pipeline_v2.onnx").as_deref(),
        Some(
            "https://huggingface.co/andraniksargsyan/migan/resolve/\
             406830d0fa60666da0071c342ad2fbc8f30c5c64/migan_pipeline_v2.onnx"
        )
    );
    for (name, published) in [
        (
            "efficient_sam_vitt_encoder.onnx",
            "efficientsam_ti_encoder.onnx",
        ),
        (
            "efficient_sam_vitt_decoder.onnx",
            "efficientsam_ti_decoder.onnx",
        ),
    ] {
        let url = format!(
            "https://huggingface.co/spaces/yunyangx/EfficientSAM/resolve/\
             d8dbb1eee73bfb3392aa6f6e8944aeb13f3f4036/{published}"
        );
        assert_eq!(second("efficientsam_ti", name), Some(url));
    }
    // The file of MODNet is Xenova's export, which is published on Hugging Face alone.
    assert_eq!(
        second("modnet", "modnet_photographic_portrait_matting.onnx").as_deref(),
        Some(
            "https://huggingface.co/Xenova/modnet/resolve/\
             fa2fa546052fba4c08921230a26cc69a333fca12/onnx/model.onnx"
        )
    );
    // Silero VAD, VitTrack and the licence texts are published on GitHub's hosts of raw files
    // and of large files, which the desktop does not fetch from: they are on the mirror alone.
    assert_eq!(second("silero_vad", "silero_vad.onnx"), None);
    assert_eq!(
        second("vittrack", "object_tracking_vittrack_2023sep.onnx"),
        None
    );
    for id in PINNED {
        for file in registry.model(id).unwrap().licence_files() {
            assert_eq!(file.urls.len(), 1, "{id} {}", file.name);
        }
    }
}

#[test]
fn the_models_converted_by_the_author_say_so_in_their_notice() {
    let registry = Registry::builtin();
    for id in CONVERTED {
        let notice = registry
            .model(id)
            .and_then(|entry| entry.notice.clone())
            .unwrap_or_default()
            .to_lowercase();
        assert!(
            notice.starts_with("converted to onnx from "),
            "{id}: {notice}"
        );
        assert!(
            notice.ends_with(" by the clavilux project."),
            "{id}: {notice}"
        );
    }
    let migan = registry
        .model("migan")
        .unwrap()
        .notice
        .clone()
        .unwrap_or_default();
    assert!(migan.contains("Places2"), "{migan}");
}

#[test]
fn the_gpu_runtime_of_windows_is_onnx_runtime_with_directml_and_its_licence_texts() {
    let written = Registry::parse(include_str!("models.json")).unwrap();
    // The registry built for this system holds it on Windows alone: on macOS the CPU's library
    // runs the card, with `CoreML`.
    assert_eq!(Registry::builtin().gpu().is_some(), cfg!(windows));
    let gpu = written.gpu().unwrap();
    assert_eq!(
        (gpu.id.as_str(), gpu.version.as_str()),
        ("onnxruntime-directml", "1.24.4")
    );
    let running: Vec<&str> = gpu.running_files().map(|file| file.name.as_str()).collect();
    assert_eq!(running, ["onnxruntime.dll", "DirectML.dll"]);
    let licences: Vec<&str> = gpu.licence_files().map(|file| file.name.as_str()).collect();
    assert_eq!(
        licences,
        [
            "LICENSE.txt",
            "ThirdPartyNotices.txt",
            "DirectML-LICENSE.txt"
        ]
    );
}

#[test]
fn the_versions_of_the_analysis_name_its_four_models() {
    let versions = Registry::analysis_versions();
    let ids: Vec<&str> = versions.keys().map(String::as_str).collect();
    let mut expected = ANALYSIS_MODELS.to_vec();
    expected.sort_unstable();
    assert_eq!(ids, expected);
    for (id, version) in &versions {
        assert_eq!(*version, Registry::builtin().model(id).unwrap().version);
    }
}

#[test]
fn the_mirror_of_a_registry_is_put_where_its_urls_name_it() {
    let registry = fake_registry();
    let file = registry.model("fake").unwrap().file("fake.onnx").unwrap();
    assert_eq!(file.urls, ["https://mirror.test/fake-2-fake.onnx"]);
}

#[test]
fn a_registry_is_refused_where_an_id_is_twice_a_name_is_not_plain_or_a_digest_is_not_one() {
    let entry = |id: &str, file: &str, sha256: serde_json::Value| {
        serde_json::json!({"id": id, "version": "1", "title": id, "licence": "MIT",
            "files": [{"name": file, "size": null, "sha256": sha256, "urls": []}]})
    };
    let registry = |models: Vec<serde_json::Value>| {
        serde_json::json!({"version": 1, "mirror": "", "runtimes": [], "models": models})
            .to_string()
    };
    let good = registry(vec![entry("a", "a.onnx", serde_json::Value::Null)]);
    assert!(Registry::parse(&good).is_ok());
    for refused in [
        registry(vec![
            entry("a", "a.onnx", serde_json::Value::Null),
            entry("a", "b.onnx", serde_json::Value::Null),
        ]),
        registry(vec![
            entry("a", "a.onnx", serde_json::Value::Null),
            entry("A", "b.onnx", serde_json::Value::Null),
        ]),
        registry(vec![entry("a", "Imported.JSON", serde_json::Value::Null)]),
        registry(vec![entry("a", "../a.onnx", serde_json::Value::Null)]),
        registry(vec![entry("a", "a\\b.onnx", serde_json::Value::Null)]),
        registry(vec![entry("..", "a.onnx", serde_json::Value::Null)]),
        registry(vec![entry("a", IMPORTED, serde_json::Value::Null)]),
        registry(vec![entry("a", "a.onnx.part", serde_json::Value::Null)]),
        registry(vec![entry("a", "a.onnx", serde_json::json!("ABC"))]),
        good.replace("\"version\":1", "\"version\":2"),
        good.replace("\"title\"", "\"heading\""),
    ] {
        assert!(
            matches!(Registry::parse(&refused), Err(InferError::Corrupt(_))),
            "{refused}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Paths.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_data_root_named_by_clavilux_ai_home_wins_over_every_other() {
    let dir = tempfile::tempdir().unwrap();
    let named = dir.path().join("named");
    let named_text = named.to_str().unwrap();
    let local = dir.path().join("local");
    let pairs = [
        ("CLAVILUX_AI_HOME", named_text),
        ("LOCALAPPDATA", local.to_str().unwrap()),
        ("CLAVILUX_HOME", local.to_str().unwrap()),
    ];
    let found = Paths::from_lookup(&variables(&pairs), None);
    assert_eq!(found.root(), absolute(&named));
    assert_eq!(found.settings(), absolute(&named).join("ai.json"));
}

#[test]
fn the_data_root_is_the_local_application_data_on_windows_and_the_home_of_clavilux_elsewhere() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("local");
    let home = dir.path().join("home");
    let pairs = [
        ("LOCALAPPDATA", local.to_str().unwrap()),
        ("CLAVILUX_HOME", home.to_str().unwrap()),
    ];
    let found = Paths::from_lookup(&variables(&pairs), None);
    let expected = if cfg!(windows) {
        local.join("Clavilux")
    } else {
        home.join("ai")
    };
    assert_eq!(found.root(), absolute(&expected));
}

#[test]
fn without_clavilux_home_the_data_root_is_in_the_folder_of_clavilux_in_the_users_home() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user");
    let variable = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let pairs = [(variable, user.to_str().unwrap())];
    let found = Paths::from_lookup(&variables(&pairs), None);
    assert_eq!(found.root(), absolute(&user.join(".clavilux").join("ai")));
}

#[test]
fn the_folders_that_an_older_version_named_otherwise_are_used_until_they_are_renamed() {
    let dir = tempfile::tempdir().unwrap();
    let user = dir.path().join("user");
    let home = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    let pairs = [(home, user.to_str().unwrap())];
    let lookup = variables(&pairs);
    // Neither there: the new name, with the former one beside it.
    assert_eq!(
        crate::paths::user_folder(&lookup),
        Some(user.join(".clavilux"))
    );
    if !cfg!(windows) {
        let found = Paths::from_lookup(&lookup, None);
        assert_eq!(found.root(), absolute(&user.join(".clavilux").join("ai")));
        let former = absolute(&user.join(".columbina").join("ai"));
        assert_eq!(found.former_root(), Some(former.as_path()));
    }
    // Only the former there, as where it could not be renamed: the former.
    std::fs::create_dir_all(user.join(".columbina")).unwrap();
    assert_eq!(
        crate::paths::user_folder(&lookup),
        Some(user.join(".columbina"))
    );
    if !cfg!(windows) {
        let found = Paths::from_lookup(&lookup, None);
        assert_eq!(found.root(), absolute(&user.join(".columbina").join("ai")));
        assert_eq!(found.former_root(), None);
    }
    // Both there: the new.
    std::fs::create_dir_all(user.join(".clavilux")).unwrap();
    assert_eq!(
        crate::paths::user_folder(&lookup),
        Some(user.join(".clavilux"))
    );
    // A folder that is named is taken as it is.
    let named = dir.path().join("named");
    let pairs = [
        (home, user.to_str().unwrap()),
        ("CLAVILUX_HOME", named.to_str().unwrap()),
    ];
    assert_eq!(
        crate::paths::user_folder(&variables(&pairs)),
        Some(named.clone())
    );
}

#[test]
fn the_data_root_of_an_older_version_in_the_local_application_data_is_renamed_where_it_can_be() {
    let dir = tempfile::tempdir().unwrap();
    let local = dir.path().join("local");
    let (former, current) = (local.join("Columbina"), local.join("Clavilux"));
    std::fs::create_dir_all(former.join("models")).unwrap();
    std::fs::write(former.join("ai.json"), b"{}").unwrap();
    if cfg!(windows) {
        let pairs = [("LOCALAPPDATA", local.to_str().unwrap())];
        let found = Paths::from_lookup(&variables(&pairs), None);
        assert_eq!(found.root(), absolute(&current));
        assert_eq!(found.former_root(), Some(absolute(&former).as_path()));
        let renamed = found.renamed().unwrap();
        assert_eq!((&renamed.from, &renamed.to), (&former, &current));
        assert_eq!(renamed.error, None);
        assert!(current.join("ai.json").is_file());
        assert!(!former.exists());
        // Once renamed, it is found so, and nothing is renamed again.
        let again = Paths::from_lookup(&variables(&pairs), None);
        assert_eq!(again.root(), absolute(&current));
        assert_eq!(again.renamed(), None);
        // The folder named by the desktop where it could not rename it is taken as it is.
        let named = [
            ("LOCALAPPDATA", local.to_str().unwrap()),
            ("CLAVILUX_AI_HOME", current.to_str().unwrap()),
        ];
        assert_eq!(Paths::from_lookup(&variables(&named), None).renamed(), None);
        std::fs::rename(&current, &former).unwrap();
    }
    // Where it cannot be renamed, the former folder is used, and why is told.
    let nowhere = dir.path().join("no folder").join("Clavilux");
    let (root, former_root, renamed) =
        crate::paths::current_or_renamed(nowhere.clone(), former.clone());
    assert_eq!((root, former_root), (former.clone(), None));
    let renamed = renamed.unwrap();
    assert_eq!((renamed.from, renamed.to), (former.clone(), nowhere));
    assert!(renamed.error.is_some());
    assert!(former.join("ai.json").is_file());
}

#[test]
fn the_cpu_library_is_the_one_shipped_beside_the_executable_unless_clavilux_ort_names_another() {
    let dir = tempfile::tempdir().unwrap();
    let executable = dir.path().join("engine");
    let shipped = Paths::from_lookup(&variables(&[]), Some(&executable));
    assert_eq!(
        shipped.cpu_library(),
        Some(absolute(&executable.join("onnxruntime").join(library_name())).as_path())
    );
    let folder = dir.path().join("ort");
    std::fs::create_dir_all(&folder).unwrap();
    let pairs = [("CLAVILUX_ORT", folder.to_str().unwrap())];
    let in_folder = Paths::from_lookup(&variables(&pairs), Some(&executable));
    assert_eq!(
        in_folder.cpu_library(),
        Some(absolute(&folder.join(library_name())).as_path())
    );
    let library = dir.path().join("elsewhere").join("custom.dll");
    let pairs = [("CLAVILUX_ORT", library.to_str().unwrap())];
    let named = Paths::from_lookup(&variables(&pairs), Some(&executable));
    assert_eq!(named.cpu_library(), Some(absolute(&library).as_path()));
    let nowhere = Paths::from_lookup(&variables(&[]), None);
    assert_eq!(nowhere.cpu_library(), None);
}

#[test]
fn the_files_of_models_and_runtimes_have_their_folders_and_parts_under_the_data_root() {
    let dir = tempfile::tempdir().unwrap();
    let found = paths_in(dir.path());
    let root = absolute(&dir.path().join("ai"));
    let registry = fake_registry();
    let entry = registry.model("fake").unwrap();
    let file = found.file(Kind::Model, entry, "fake.onnx");
    assert_eq!(
        file,
        root.join("models").join("fake").join("2").join("fake.onnx")
    );
    assert_eq!(
        Paths::part(&file),
        root.join("models")
            .join("fake")
            .join("2")
            .join("fake.onnx.part")
    );
    assert_eq!(
        found.imported(Kind::Model, entry),
        root.join("models").join("fake").join("2").join(IMPORTED)
    );
    assert_eq!(
        found.folder(Kind::Runtime, "onnxruntime-directml", "1.24.4"),
        root.join("runtime")
            .join("onnxruntime-directml")
            .join("1.24.4")
    );
    assert_eq!(
        found.gpu_folder(&Registry::parse(include_str!("models.json")).unwrap()),
        Some(
            root.join("runtime")
                .join("onnxruntime-directml")
                .join("1.24.4")
        )
    );
    assert_eq!(found.gpu_folder(&registry), None);
}

// ---------------------------------------------------------------------------------------------
// The runtime, with no library of ONNX Runtime.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_runtime_made_without_a_library_loads_nothing_and_says_why_models_cannot_run() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    let state = runtime.state();
    assert!(!state.available);
    assert_eq!(state.loaded, None);
    assert_eq!(state.cpu, None);
    assert_eq!((state.device, state.wanted), (Device::Cpu, Device::Cpu));
    assert_eq!(state.problem.as_deref(), Some(problem::NO_RUNTIME));
    let detail = state.detail.unwrap_or_default();
    assert!(detail.contains(&library_name()), "{detail}");
    assert!(!state.gpu.installed);
    // The version of the GPU runtime that the registry names, on Windows; on macOS that of the
    // CPU's library, which is not there.
    let gpu_version = if cfg!(windows) { Some("1.24.4") } else { None };
    assert_eq!(state.gpu.version.as_deref(), gpu_version);
    assert_eq!(runtime.memory().models, 0);
    assert_eq!(runtime.notes(), [] as [String; 0]);
}

#[test]
fn the_environment_without_a_library_is_refused_as_missing_and_nothing_is_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    let refused = runtime.environment().unwrap_err();
    assert!(matches!(refused, InferError::Missing(_)), "{refused:?}");
    let state = runtime.state();
    assert_eq!(state.loaded, None);
    assert_eq!(state.problem.as_deref(), Some(problem::NO_RUNTIME));
}

#[test]
fn the_gpu_wanted_without_its_runtime_falls_back_to_the_cpu_and_says_why() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    let state = runtime.state();
    assert_eq!((state.wanted, state.device), (Device::Gpu, Device::Cpu));
    assert!(!state.gpu.installed);
    // Without the CPU library either, the CPU's lack is what stops models.
    assert_eq!(state.problem.as_deref(), Some(problem::NO_RUNTIME));
    assert!(runtime.environment().is_err());
    assert_eq!(runtime.state().loaded, None);
}

#[cfg(windows)]
#[test]
fn a_gpu_runtime_installed_after_it_was_missing_is_what_models_would_run_on_again() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    assert!(runtime.environment().is_err());
    // Its libraries put in place by hand (no library is loaded: these are not ones).
    for name in ["onnxruntime.dll", "DirectML.dll"] {
        let chosen = dir.path().join("downloads").join(name);
        write(&chosen, b"not a library");
        runtime.import(GPU_RUNTIME, &chosen).unwrap();
    }
    let state = runtime.state();
    assert!(state.gpu.installed);
    assert_eq!((state.available, state.device), (true, Device::Gpu));
    // Its lack, told when it was looked for, is no longer what stops models.
    assert_eq!(state.problem, None);
    assert_eq!(state.loaded, None);
}

#[cfg(target_os = "macos")]
#[test]
fn on_macos_the_card_runs_with_the_library_of_the_cpu_and_nothing_is_installed_for_it() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    // No runtime of the card is downloaded or imported: the registry built here holds none.
    let ids: Vec<&str> = runtime
        .registry()
        .runtimes
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    assert_eq!(ids, [] as [&str; 0]);
    let directml = dir.path().join("downloads").join("DirectML.dll");
    write(&directml, b"not a library");
    let refused = runtime.import(GPU_RUNTIME, &directml);
    assert!(
        matches!(refused, Err(InferError::Missing(_))),
        "{refused:?}"
    );
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    let state = runtime.state();
    assert_eq!((state.wanted, state.device), (Device::Gpu, Device::Cpu));
    assert!(!state.gpu.installed);
    // Without the CPU's library there is none for the card either: its lack is what is told.
    assert_eq!(state.problem.as_deref(), Some(problem::NO_RUNTIME));
    // The CPU's library put in place (none that loads): it is the card's too, and what keeps it
    // from loading keeps the card from running.
    write(
        &dir.path().join("onnxruntime").join(library_name()),
        b"not a library",
    );
    let state = runtime.state();
    assert!(state.gpu.installed);
    assert_eq!(state.gpu.version, None);
    assert!(!state.available);
    assert_eq!((state.wanted, state.device), (Device::Gpu, Device::Cpu));
    assert_eq!(state.problem.as_deref(), Some(problem::RUNTIME_FAILED));
    // Loading it fails for the card, then for the processor: the library is what is told.
    assert!(matches!(runtime.environment(), Err(InferError::Load(_))));
    let state = runtime.state();
    assert_eq!(state.loaded, None);
    assert_eq!(state.problem.as_deref(), Some(problem::RUNTIME_FAILED));
}

#[test]
fn the_device_wanted_is_written_into_ai_json_and_read_by_the_next_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    assert_eq!(runtime.wanted(), Device::Cpu);
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    let settings = dir.path().join("ai").join("ai.json");
    assert_eq!(
        std::fs::read_to_string(settings).unwrap(),
        r#"{"device":"gpu"}"#
    );
    assert_eq!(runtime.wanted(), Device::Gpu);
    assert_eq!(Runtime::new(paths_in(dir.path())).wanted(), Device::Gpu);
    assert_eq!(runtime.set_wanted(Device::Cpu), Ok(false));
    assert_eq!(Runtime::new(paths_in(dir.path())).wanted(), Device::Cpu);
}

#[test]
fn settings_that_cannot_be_read_leave_the_cpu_wanted() {
    let dir = tempfile::tempdir().unwrap();
    write(
        &dir.path().join("ai").join("ai.json"),
        b"{\"device\": \"card\"}",
    );
    assert_eq!(Runtime::new(paths_in(dir.path())).wanted(), Device::Cpu);
}

#[test]
fn every_entry_as_built_is_missing_where_it_is_pinned_and_unpinned_where_it_is_not() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(paths_in(dir.path()));
    let statuses = runtime.statuses();
    let built = Registry::builtin();
    assert_eq!(statuses.len(), built.runtimes.len() + built.models.len());
    for status in statuses {
        let expected = if PINNED.contains(&status.id.as_str()) {
            State::Missing
        } else {
            State::Unpinned
        };
        assert_eq!(status.state, expected, "{}", status.id);
        assert!(!status.loaded, "{}", status.id);
        assert!(status.licence_missing, "{}", status.id);
        for file in &status.files {
            assert_eq!(file.state, State::Missing, "{} {}", status.id, file.name);
            assert!(
                file.path.starts_with(runtime.paths().root()),
                "{}",
                file.name
            );
        }
    }
}

#[test]
fn a_pinned_entry_is_missing_then_partial_then_corrupt_then_installed_as_its_files_come() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    assert_eq!(runtime.status("fake").unwrap().state, State::Missing);
    let entry = runtime.registry().model("fake").unwrap();
    let model = runtime.paths().file(Kind::Model, entry, "fake.onnx");
    write(&Paths::part(&model), b"the first bytes");
    assert_eq!(runtime.status("fake").unwrap().state, State::Partial);
    write(&model, b"the bytes of another model");
    assert_eq!(runtime.status("fake").unwrap().state, State::Corrupt);
    write(&model, MODEL_BYTES);
    let status = runtime.status("fake").unwrap();
    assert_eq!(status.state, State::Installed);
    assert!(status.licence_missing);
    write(
        &runtime.paths().file(Kind::Model, entry, "LICENSE"),
        LICENCE_BYTES,
    );
    let status = runtime.verify("fake").unwrap();
    assert_eq!(status.state, State::Installed);
    assert!(!status.licence_missing);
}

#[test]
fn an_entry_that_is_not_pinned_reports_unpinned_even_with_its_file_put_in_place_by_hand() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    assert_eq!(runtime.status("loose").unwrap().state, State::Unpinned);
    let entry = runtime.registry().model("loose").unwrap();
    write(
        &runtime.paths().file(Kind::Model, entry, "loose.onnx"),
        MODEL_BYTES,
    );
    let status = runtime.status("loose").unwrap();
    assert_eq!(status.state, State::Unpinned);
    assert_eq!(status.files[0].state, State::Unpinned);
    let refused = runtime.session("loose", "loose.onnx").unwrap_err();
    assert!(matches!(refused, InferError::Unpinned(_)), "{refused:?}");
}

#[test]
fn an_entry_is_judged_by_its_files_that_run_and_its_licence_texts_are_told_apart() {
    let registry = fake_registry();
    let pinned = registry.model("fake").unwrap();
    let loose = registry.model("loose").unwrap();
    // The states are of the file that runs, then of the licence text.
    for (states, expected) in [
        ([State::Installed, State::Missing], State::Installed),
        ([State::Imported, State::Installed], State::Imported),
        ([State::Corrupt, State::Installed], State::Corrupt),
        ([State::Partial, State::Installed], State::Partial),
        ([State::Missing, State::Installed], State::Missing),
    ] {
        assert_eq!(
            entry_state(pinned, &states, Device::Cpu),
            expected,
            "{states:?}"
        );
    }
    for (states, expected) in [
        ([State::Missing, State::Missing], State::Unpinned),
        ([State::Unpinned, State::Imported], State::Unpinned),
        ([State::Imported, State::Missing], State::Imported),
    ] {
        assert_eq!(
            entry_state(loose, &states, Device::Cpu),
            expected,
            "{states:?}"
        );
    }
}

#[test]
fn a_record_of_imports_that_is_not_there_or_not_one_is_taken_as_empty() {
    let dir = tempfile::tempdir().unwrap();
    let record = dir.path().join(IMPORTED);
    assert_eq!(Imported::read(&record), Imported::default());
    write(&record, b"{\"files\": [1, 2]}");
    assert_eq!(Imported::read(&record), Imported::default());
    write(&record, b"{\"files\": {\"a.onnx\": \"00\"}}");
    assert_eq!(Imported::read(&record).files.len(), 1);
}

#[test]
fn an_import_of_a_pinned_file_of_its_digest_installs_it_and_one_of_another_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    let chosen = dir.path().join("downloads").join("fake.onnx");
    write(&chosen, b"not the model pinned");
    let refused = runtime.import("fake", &chosen).unwrap_err();
    assert!(matches!(refused, InferError::Corrupt(_)), "{refused:?}");
    let status = runtime.status("fake").unwrap();
    assert_eq!(status.state, State::Missing);
    assert!(!status.files[0].path.exists());
    assert!(!status.files[0].part.exists());
    write(&chosen, MODEL_BYTES);
    let status = runtime.import("fake", &chosen).unwrap();
    assert_eq!(status.state, State::Installed);
    assert!(status.licence_missing);
    assert_eq!(std::fs::read(&status.files[0].path).unwrap(), MODEL_BYTES);
    // A pinned file is not recorded as imported: the registry is what it is known by.
    let entry = runtime.registry().model("fake").unwrap();
    assert!(!runtime.paths().imported(Kind::Model, entry).exists());
}

#[test]
fn an_import_of_a_file_that_is_not_pinned_records_its_digest_and_tells_the_licence_missing() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    // The entry has one file that runs: the file chosen is taken as it, whatever its name.
    let chosen = dir
        .path()
        .join("downloads")
        .join("model-from-elsewhere.onnx");
    write(&chosen, MODEL_BYTES);
    let status = runtime.import("loose", &chosen).unwrap();
    assert_eq!(status.state, State::Imported);
    assert!(status.licence_missing);
    let entry = runtime.registry().model("loose").unwrap();
    let record = std::fs::read_to_string(runtime.paths().imported(Kind::Model, entry)).unwrap();
    let expected = format!(
        r#"{{"files":{{"loose.onnx":"{}"}}}}"#,
        sha256_of(MODEL_BYTES)
    );
    assert_eq!(record, expected);
    let licence = dir.path().join("downloads").join("LICENSE");
    write(&licence, LICENCE_BYTES);
    let status = runtime.import("loose", &licence).unwrap();
    assert_eq!(status.state, State::Imported);
    assert!(!status.licence_missing);
    // A file changed by hand after its import no longer passes.
    write(
        &runtime.paths().file(Kind::Model, entry, "loose.onnx"),
        b"changed",
    );
    assert_eq!(runtime.status("loose").unwrap().state, State::Corrupt);
}

#[test]
fn an_import_of_what_is_not_a_file_or_into_an_entry_that_is_not_known_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    let folder = dir.path().join("a-folder");
    std::fs::create_dir_all(&folder).unwrap();
    assert!(matches!(
        runtime.import("loose", &folder),
        Err(InferError::Missing(_))
    ));
    let chosen = dir.path().join("fake.onnx");
    write(&chosen, MODEL_BYTES);
    assert!(matches!(
        runtime.import("nothing", &chosen),
        Err(InferError::Missing(_))
    ));
}

#[test]
fn removing_an_entry_deletes_its_files_their_parts_and_its_record_of_imports() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    let chosen = dir.path().join("loose.onnx");
    write(&chosen, MODEL_BYTES);
    runtime.import("loose", &chosen).unwrap();
    let entry = runtime.registry().model("loose").unwrap();
    let licence = runtime.paths().file(Kind::Model, entry, "LICENSE");
    write(&Paths::part(&licence), b"half a licence");
    let status = runtime.remove("loose").unwrap();
    assert_eq!(status.state, State::Unpinned);
    for file in &status.files {
        assert!(!file.path.exists(), "{}", file.name);
        assert!(!file.part.exists(), "{}", file.name);
    }
    assert!(!runtime.paths().imported(Kind::Model, entry).exists());
    assert!(!runtime.paths().entry_folder(Kind::Model, entry).exists());
    assert!(chosen.exists());
}

#[test]
fn a_session_of_a_model_whose_file_is_missing_is_refused_before_anything_is_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    let refused = runtime.session("fake", "fake.onnx").unwrap_err();
    assert!(matches!(refused, InferError::Missing(_)), "{refused:?}");
    for (model, file) in [
        ("nothing", "fake.onnx"),
        ("fake", "other.onnx"),
        ("fake", "LICENSE"),
    ] {
        let refused = runtime.session(model, file).unwrap_err();
        assert!(
            matches!(refused, InferError::Missing(_)),
            "{model} {file}: {refused:?}"
        );
    }
    assert_eq!(runtime.state().loaded, None);
    assert!(!runtime.is_loaded("fake"));
}

#[test]
fn a_session_of_a_file_of_another_digest_is_refused_as_corrupt() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    let entry = runtime.registry().model("fake").unwrap();
    write(
        &runtime.paths().file(Kind::Model, entry, "fake.onnx"),
        b"tampered",
    );
    let refused = runtime.session("fake", "fake.onnx").unwrap_err();
    assert!(matches!(refused, InferError::Corrupt(_)), "{refused:?}");
}

#[test]
fn a_run_whose_cancel_is_set_is_cancelled_before_anything_is_looked_at() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    let cancel = Cancel::new();
    cancel.cancel();
    let input = Input::F32 {
        shape: vec![1, 3, 1, 1],
        data: vec![0.0; 3],
    };
    let ran = runtime.run("fake", "fake.onnx", vec![input.clone()], &cancel);
    assert_eq!(ran, Err(InferError::Cancelled));
    let ran = runtime.run("fake", "fake.onnx", vec![input], &Cancel::new());
    assert!(matches!(ran, Err(InferError::Missing(_))), "{ran:?}");
}

#[test]
fn letting_go_of_sessions_that_were_never_made_changes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), fake_registry());
    runtime.unload(Some("fake"));
    runtime.unload(None);
    assert!(!runtime.is_loaded("fake"));
    assert_eq!(runtime.memory().models, 0);
}

/// Needs a library of ONNX Runtime 1.24 or later named by `CLAVILUX_ORT`, and runs alone (it
/// loads the library for the whole process).
#[test]
#[ignore = "needs ONNX Runtime 1.24 or later named by CLAVILUX_ORT, run alone"]
fn a_cpu_library_named_by_clavilux_ort_is_loaded_once_and_told_with_its_version() {
    let dir = tempfile::tempdir().unwrap();
    let cpu = Paths::from_env().cpu_library().map(Path::to_owned);
    let runtime = Runtime::new(Paths::new(dir.path().join("ai"), cpu));
    let state = runtime.state();
    assert!(state.available, "{state:?}");
    runtime.environment().unwrap();
    runtime.environment().unwrap();
    let loaded = runtime.state().loaded.unwrap();
    assert_eq!(loaded.device, Device::Cpu);
    assert!(loaded.version.starts_with("1."), "{}", loaded.version);
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(true));
}

// ---------------------------------------------------------------------------------------------
// Cancelling.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_cancel_set_through_one_of_its_clones_is_set_for_all() {
    let cancel = Cancel::new();
    let clone = cancel.clone();
    assert!(!cancel.is_cancelled());
    clone.cancel();
    assert!(cancel.is_cancelled());
    assert!(clone.is_cancelled());
}

#[test]
fn the_watcher_of_a_run_terminates_it_once_as_soon_as_its_cancel_is_set() {
    let cancel = Cancel::new();
    let terminated = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&terminated);
    let watcher = Watcher::start(cancel.clone(), move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    std::thread::sleep(Duration::from_millis(30));
    assert_eq!(terminated.load(Ordering::SeqCst), 0);
    cancel.cancel();
    let since = Instant::now();
    while terminated.load(Ordering::SeqCst) == 0 && since.elapsed() < WATCHER_SEES {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(watcher.stop());
    assert_eq!(terminated.load(Ordering::SeqCst), 1);
}

#[test]
fn a_watcher_stopped_before_its_cancel_is_set_terminates_nothing() {
    let cancel = Cancel::new();
    let terminated = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&terminated);
    let watcher = Watcher::start(cancel.clone(), move || {
        counted.fetch_add(1, Ordering::SeqCst);
    });
    assert!(!watcher.stop());
    cancel.cancel();
    std::thread::sleep(WATCHER_STOPPED);
    assert_eq!(terminated.load(Ordering::SeqCst), 0);
}

#[test]
fn a_cancelled_run_and_any_other_failure_are_told_as_the_reasons_of_a_job() {
    assert_eq!(InferError::Cancelled.reason(), "cancelled");
    for (error, reason) in [
        (InferError::Missing("m".to_owned()), "model"),
        (InferError::Corrupt("c".to_owned()), "model_corrupt"),
        (InferError::Unpinned("u".to_owned()), "model_unpinned"),
        (InferError::Run("r".to_owned()), "model_run"),
        (InferError::Run("Out of memory".to_owned()), "model_memory"),
        (
            InferError::Run("Invalid protobuf".to_owned()),
            "model_invalid",
        ),
        (InferError::Load("l".to_owned()), "model_runtime"),
        (
            InferError::Version {
                found: 20,
                needed: 24,
            },
            "model_runtime",
        ),
        (InferError::Io("i".to_owned()), "model_io"),
    ] {
        assert_eq!(error.reason(), reason, "{error:?}");
    }
}

// ---------------------------------------------------------------------------------------------
// Outputs in the registry's order.
// ---------------------------------------------------------------------------------------------

fn output(name: &str, value: f32) -> Output {
    Output {
        name: name.to_owned(),
        shape: vec![1],
        data: OutputData::F32(vec![value]),
    }
}

fn names(outputs: &[Output]) -> Vec<&str> {
    outputs.iter().map(|output| output.name.as_str()).collect()
}

#[test]
fn outputs_named_as_the_registry_declares_them_are_put_in_its_order() {
    let given = vec![output("scores", 1.0), output("boxes", 2.0)];
    let ordered = in_order(given, &["boxes", "scores"]);
    assert_eq!(names(&ordered), ["boxes", "scores"]);
}

#[test]
fn outputs_named_otherwise_keep_the_places_that_the_names_declared_leave() {
    let given = vec![output("Identity", 1.0), output("scores", 2.0)];
    let ordered = in_order(given, &["boxes", "scores"]);
    assert_eq!(names(&ordered), ["Identity", "scores"]);
    let given = vec![output("a", 1.0), output("b", 2.0), output("c", 3.0)];
    let ordered = in_order(given, &["c"]);
    assert_eq!(names(&ordered), ["c", "a", "b"]);
}

// ---------------------------------------------------------------------------------------------
// Tensors of pictures.
// ---------------------------------------------------------------------------------------------

/// A picture of two pixels across and one down.
fn two_pixels() -> Plane<[f32; 3]> {
    plane(2, 1, vec![[0.1, 0.2, 0.3], [0.4, 0.5, 0.6]])
}

#[test]
fn a_picture_is_packed_channels_first_or_with_each_pixels_channels_together() {
    assert_eq!(
        tensor::nchw(&two_pixels()),
        Input::F32 {
            shape: vec![1, 3, 1, 2],
            data: vec![0.1, 0.4, 0.2, 0.5, 0.3, 0.6],
        }
    );
    assert_eq!(
        tensor::nhwc(&two_pixels()),
        Input::F32 {
            shape: vec![1, 1, 2, 3],
            data: vec![0.1, 0.2, 0.3, 0.4, 0.5, 0.6],
        }
    );
    let bytes = plane(2, 1, vec![[1_u8, 2, 3], [4, 5, 6]]);
    assert_eq!(
        tensor::nchw_u8(&bytes),
        Input::U8 {
            shape: vec![1, 3, 1, 2],
            data: vec![1, 4, 2, 5, 3, 6],
        }
    );
    let mask = plane(2, 1, vec![0_u8, 255]);
    let packed = tensor::mask_u8(&mask);
    assert_eq!(packed.shape(), [1, 1, 1, 2]);
    assert_eq!((packed.element(), packed.samples()), (Element::U8, 2));
}

#[test]
fn an_output_that_is_a_picture_is_unpacked_from_either_layout() {
    let Input::F32 { data, .. } = tensor::nchw(&two_pixels()) else {
        panic!("floats");
    };
    let first = Output {
        name: "y".to_owned(),
        shape: vec![1, 3, 1, 2],
        data: OutputData::F32(data),
    };
    assert_eq!(
        tensor::output_picture(&first, Layout::Nchw),
        Ok(two_pixels())
    );
    let green = tensor::output_channel(&first, Layout::Nchw, 1).unwrap();
    assert_eq!(green, plane(2, 1, vec![0.2, 0.5]));
    let Input::F32 { data, .. } = tensor::nhwc(&two_pixels()) else {
        panic!("floats");
    };
    let together = Output {
        name: "y".to_owned(),
        shape: vec![1, 1, 2, 3],
        data: OutputData::F32(data),
    };
    assert_eq!(
        tensor::output_picture(&together, Layout::Nhwc),
        Ok(two_pixels())
    );
    let blue = tensor::output_channel(&together, Layout::Nhwc, 2).unwrap();
    assert_eq!(blue, plane(2, 1, vec![0.3, 0.6]));
    assert!(tensor::output_channel(&together, Layout::Nhwc, 3).is_err());
    let Input::U8 { data, .. } = tensor::nchw_u8(&plane(1, 1, vec![[7_u8, 8, 9]])) else {
        panic!("bytes");
    };
    let bytes = Output {
        name: "result".to_owned(),
        shape: vec![1, 3, 1, 1],
        data: OutputData::U8(data),
    };
    assert_eq!(
        tensor::output_picture_u8(&bytes),
        Ok(plane(1, 1, vec![[7, 8, 9]]))
    );
}

#[test]
fn an_output_of_another_type_or_shape_than_asked_is_a_failed_run() {
    let bytes = Output {
        name: "y".to_owned(),
        shape: vec![1, 3, 1, 1],
        data: OutputData::U8(vec![1, 2, 3]),
    };
    assert!(matches!(bytes.f32(), Err(InferError::Run(_))));
    assert_eq!(bytes.u8(), Ok([1_u8, 2, 3].as_slice()));
    let negative = Output {
        name: "y".to_owned(),
        shape: vec![1, -1],
        data: OutputData::F32(vec![]),
    };
    assert!(matches!(negative.dims(), Err(InferError::Run(_))));
    let short = Output {
        name: "y".to_owned(),
        shape: vec![1, 3, 2, 2],
        data: OutputData::F32(vec![0.0; 5]),
    };
    assert!(matches!(
        tensor::output_picture(&short, Layout::Nchw),
        Err(InferError::Run(_))
    ));
}

#[test]
fn a_letterbox_scales_a_picture_to_fit_centres_it_and_maps_its_corners_back() {
    let place = tensor::Letterbox::of(400, 200, 192);
    assert_eq!(place.scale, [0.48, 0.48]);
    assert_eq!(place.offset, [0.0, 48.0]);
    for corner in [[0.0, 0.0], [400.0, 0.0], [0.0, 200.0], [400.0, 200.0]] {
        let back = place.to_picture(place.to_input(corner));
        assert!(
            close(back[0], corner[0]) && close(back[1], corner[1]),
            "{corner:?} {back:?}"
        );
    }
    let [right, bottom] = place.to_input([400.0, 200.0]);
    assert!(
        close(right, 192.0) && close(bottom, 144.0),
        "{right} {bottom}"
    );
    // A picture taller than wide is centred across.
    let tall = tensor::Letterbox::of(100, 400, 192);
    assert_eq!((tall.scale, tall.offset), ([0.48, 0.48], [72.0, 0.0]));
}

#[test]
fn a_letterboxed_picture_fills_the_bands_and_holds_the_picture_where_the_letterbox_says() {
    let picture = plane(4, 2, vec![[1.0, 1.0, 1.0]; 8]);
    let (boxed, place) = tensor::letterboxed(&picture, 8, [0.0, 0.0, 0.0]);
    assert_eq!((boxed.width, boxed.height), (8, 8));
    assert_eq!(place.offset, [0.0, 2.0]);
    for y in 0..8_usize {
        let inside = (2..6).contains(&y);
        for x in 0..8_usize {
            let expected = if inside { 1.0 } else { 0.0 };
            assert_eq!(boxed.data[y * 8 + x], [expected; 3], "{x} {y}");
        }
    }
}

#[test]
fn a_picture_resampled_keeps_a_constant_averages_where_it_shrinks_and_blends_where_it_grows() {
    let constant = plane(5, 3, vec![[0.25, 0.5, 0.75]; 15]);
    let resized = tensor::resized(&constant, 7, 2);
    assert_eq!((resized.width, resized.height), (7, 2));
    for pixel in &resized.data {
        assert!(
            pixel
                .iter()
                .zip([0.25, 0.5, 0.75])
                .all(|(value, expected)| close(*value, expected)),
            "{pixel:?}"
        );
    }
    let row = plane(4, 1, vec![0.0_f32, 1.0, 2.0, 3.0]);
    let shrunk = tensor::resized_plane(&row, 2, 1);
    assert!(
        close(shrunk.data[0], 0.5) && close(shrunk.data[1], 2.5),
        "{:?}",
        shrunk.data
    );
    let pair = plane(2, 1, vec![0.0_f32, 4.0]);
    let grown = tensor::resized_plane(&pair, 4, 1);
    let expected = [0.0, 1.0, 3.0, 4.0];
    assert!(
        grown
            .data
            .iter()
            .zip(expected)
            .all(|(value, expected)| close(*value, expected)),
        "{:?}",
        grown.data
    );
}

#[test]
fn a_picture_is_normalised_by_its_channels_and_taken_to_a_range() {
    let picture = plane(1, 1, vec![[0.5, 0.5, 0.5]]);
    let normalised = tensor::normalised(&picture, [0.5, 0.25, 0.0], [0.5, 0.25, 2.0]);
    assert_eq!(normalised.data, [[0.0, 1.0, 0.25]]);
    let ranged = tensor::ranged(&plane(2, 1, vec![[0.0; 3], [1.0; 3]]), [-1.0, 1.0]);
    assert_eq!(ranged.data, [[-1.0; 3], [1.0; 3]]);
}

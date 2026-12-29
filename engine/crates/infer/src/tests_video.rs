//! What the video models add to the crate (§8.1–8.2 of the video AI spec): the registry's new
//! fields and its refusals, the graphs of a model by device, the state of an entry by device and
//! what a download of one device checks, the device of a model told before any library is
//! loaded, the key of a session by the dimensions it fixes, the files that a model reads given
//! checked, the memo of the files hashed, the admission of the graphics card's memory and the
//! idle unloading, the cache of a decoder by layer and its first step of length 0, integers of
//! 32 bits, booleans and batches, and the registry as built with every video model.
//!
//! None of these needs a library of ONNX Runtime, and none calls `ort`. They were written
//! without a build (2026-11-28) and have not run yet.
//!
//! This file holds no guessed bound: every number in it is exact.

#![allow(
    clippy::float_cmp,
    reason = "the samples stacked and split are copies, which floats hold exactly to the bit"
)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{json, Value};
use sha2::{Digest as _, Sha256};

use crate::decode::{bound_names, expand, first_shape, Layered};
use crate::paths::{library_name, Paths, HASHES};
use crate::registry::{
    CacheEntry, CacheSpec, Devices, Element, Entry, File, Kind, Registry, Role, TensorSpec,
    GPU_RUNTIME,
};
use crate::runtime::{
    admit, problem, Admission, Device, Runtime, DEFAULT_VRAM, GPU_IN_CPU_LIBRARY, IDLE,
    SHARED_MEMORY, VRAM_MARGIN,
};
use crate::session::{
    self, entry_state, key, still_kept, ByDevice, Cancel, Checks, Resident, State,
};
use crate::tensor::{batched, unbatched, Input, Output, OutputData};
use crate::{CardMemory, InferError};

// ---------------------------------------------------------------------------------------------
// What the registry as built must hold (§8.2, §8.2.1, §7.2).
// ---------------------------------------------------------------------------------------------

/// A model of video AI as the registry must hold it: where its sessions may run, the memory and
/// the card memory that it is taken to need (MiB), and its licence texts in the registry's order.
struct Video {
    id: &'static str,
    devices: Devices,
    memory_mib: u64,
    vram_mib: Option<u64>,
    licences: &'static [&'static str],
}

const fn video(
    id: &'static str,
    devices: Devices,
    memory_mib: u64,
    vram_mib: Option<u64>,
    licences: &'static [&'static str],
) -> Video {
    Video {
        id,
        devices,
        memory_mib,
        vram_mib,
        licences,
    }
}

/// The models of §8.2, in the registry's order.
const VIDEO: [Video; 24] = [
    video("silero_vad", Devices::Cpu, 32, None, &["LICENSE"]),
    video(
        "qwen3_asr_06b",
        Devices::Any,
        1400,
        Some(2300),
        &["LICENSE", "NOTICE"],
    ),
    video(
        "qwen3_aligner_06b",
        Devices::Cpu,
        1800,
        None,
        &["LICENSE", "NOTICE"],
    ),
    video(
        "whisper_large_v3_turbo",
        Devices::Any,
        1500,
        Some(2000),
        &["LICENSE"],
    ),
    video("campplus_zh_en", Devices::Cpu, 64, None, &["LICENSE"]),
    video("yamnet", Devices::Cpu, 32, None, &["LICENSE", "NOTICE"]),
    video("beat_this", Devices::Cpu, 400, None, &["LICENSE"]),
    video("transnetv2", Devices::Cpu, 128, None, &["LICENSE"]),
    video("yunet", Devices::Cpu, 16, None, &["LICENSE"]),
    video("sface", Devices::Cpu, 96, None, &["LICENSE"]),
    video(
        "dfine_n",
        Devices::Any,
        64,
        Some(256),
        &["LICENSE", "NOTICE"],
    ),
    video("vittrack", Devices::Cpu, 16, None, &["LICENSE"]),
    video("rife_425", Devices::Any, 256, Some(1500), &["LICENSE"]),
    video(
        "realesr_general_x4v3",
        Devices::Any,
        128,
        Some(1200),
        &["LICENSE"],
    ),
    video(
        "scunet_real_psnr",
        Devices::Any,
        512,
        Some(1500),
        &["LICENSE", "LICENSE-KAIR", "NOTICE"],
    ),
    video("edgetam_video", Devices::Any, 300, Some(800), &["LICENSE"]),
    video(
        "sam21_tiny_video",
        Devices::Any,
        600,
        Some(1500),
        &["LICENSE"],
    ),
    video(
        "vda_small",
        Devices::Any,
        600,
        Some(6000),
        &["LICENSE", "NOTICE"],
    ),
    video("da2_small", Devices::Any, 256, Some(800), &["LICENSE"]),
    video(
        "moge2_vits_normal",
        Devices::Any,
        400,
        Some(1200),
        &["LICENSE"],
    ),
    video(
        "bootstapir_causal",
        Devices::Any,
        700,
        Some(1500),
        &["LICENSE", "NOTICE"],
    ),
    video(
        "deepfilternet3",
        Devices::Cpu,
        64,
        None,
        &["LICENSE-MIT", "LICENSE-APACHE"],
    ),
    video(
        "uvr_mdx_voc_ft",
        Devices::Any,
        256,
        Some(800),
        &["LICENSE", "NOTICE"],
    ),
    video(
        "spleeter_4stems",
        Devices::Any,
        640,
        Some(1200),
        &["LICENSE"],
    ),
];

/// The models of the photos (§12.6 of the photo tiers spec).
const PHOTO_MODELS: usize = 10;

/// The models of video AI that the author converts to ONNX himself (marked (A) in §8.2), whose
/// notice says so.
const CONVERTED: [&str; 9] = [
    "qwen3_asr_06b",
    "qwen3_aligner_06b",
    "yamnet",
    "dfine_n",
    "rife_425",
    "realesr_general_x4v3",
    "scunet_real_psnr",
    "vda_small",
    "bootstapir_causal",
];

/// The kinds of the video jobs (§7.2, §7.7) and the tracker of §14.6: what a purpose written
/// `video:<kind>` names.
const VIDEO_KINDS: [&str; 29] = [
    "transcribe",
    "speakers",
    "subtitles",
    "intelliscript",
    "remove_silence",
    "checkerboard",
    "scene_cuts",
    "detect_cuts",
    "people",
    "classify_sound",
    "beats",
    "reframe",
    "smart_switch",
    "speed_warp",
    "smooth_cut",
    "super_scale",
    "ultra_nr",
    "magic_mask",
    "parts",
    "depth",
    "normals",
    "object_removal",
    "face_track",
    "stems",
    "leveler",
    "audio_assistant",
    "music_edit",
    "audio_pan",
    "intellitrack",
];

/// The purposes of the photo jobs.
const PHOTO_PURPOSES: [&str; 10] = [
    "subject",
    "people",
    "object",
    "sky",
    "remove",
    "upscale",
    "analyze",
    "beauty",
    "skin",
    "blemishes",
];

// ---------------------------------------------------------------------------------------------
// Helpers.
// ---------------------------------------------------------------------------------------------

fn sha256_of(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<Vec<String>>()
        .concat()
}

fn write(path: &Path, bytes: &[u8]) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, bytes).unwrap();
}

fn absolute(path: &Path) -> PathBuf {
    std::path::absolute(path).unwrap()
}

/// The paths of a data root `ai` in `dir`, and a CPU library that is not there.
fn paths_in(dir: &Path) -> Paths {
    Paths::new(
        dir.join("ai"),
        Some(dir.join("onnxruntime").join(library_name())),
    )
}

/// Put the libraries that run the card in place by hand, none that loads (nothing is loaded):
/// those of the GPU runtime on Windows, the CPU's on macOS, where it runs the card too.
fn install_card_library(runtime: &Runtime, dir: &Path) {
    if GPU_IN_CPU_LIBRARY {
        let library = runtime.paths().cpu_library().unwrap();
        std::fs::create_dir_all(library.parent().unwrap()).unwrap();
        std::fs::write(library, b"not a library").unwrap();
    } else {
        for name in ["onnxruntime.dll", "DirectML.dll"] {
            runtime
                .import(GPU_RUNTIME, &chosen(dir, name, b"not a library"))
                .unwrap();
        }
    }
}

/// A file that the user chose in the dialog of the system, named `name`, of `bytes`.
fn chosen(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join("chosen").join(name);
    write(&path, bytes);
    path
}

/// A file of a test registry named `name`: of the graph `graph` and for the device `device`
/// where they are not empty, of the role `role` where it is not empty (a file that runs, of one
/// input and one output, where it is), and pinned to the SHA-256 of its name where `pinned`.
fn file_json(name: &str, graph: &str, device: &str, role: &str, pinned: bool) -> Value {
    let mut file = json!({"name": name, "size": null, "sha256": null, "urls": []});
    if pinned {
        file["sha256"] = json!(sha256_of(name.as_bytes()));
    }
    if !graph.is_empty() {
        file["graph"] = json!(graph);
    }
    if !device.is_empty() {
        file["device"] = json!(device);
    }
    if role.is_empty() {
        file["inputs"] = json!([{"name": "x", "type": "f32", "shape": [1, -1]}]);
        file["outputs"] = json!([{"name": "y", "type": "f32", "shape": [1, -1]}]);
    } else {
        file["role"] = json!(role);
    }
    file
}

/// A registry of the model `id` alone, of the fields `fields` beside its own and of `files`.
fn registry_json(id: &str, fields: &Value, files: &[Value]) -> String {
    let mut model = json!({"id": id, "version": "1", "title": id, "licence": "MIT"});
    for (name, value) in fields.as_object().unwrap() {
        model[name] = value.clone();
    }
    model["files"] = json!(files);
    json!({"version": 1, "mirror": "", "runtimes": [], "models": [model]}).to_string()
}

/// The model `m` of a registry of it alone, of `files`.
fn model_of(files: &[Value]) -> Entry {
    Registry::parse(&registry_json("m", &json!({}), files))
        .unwrap()
        .models
        .remove(0)
}

/// A registry of the GPU runtime and of four models, none of which pins anything: `split`, of a
/// graph `encoder` of a file for each device, a configuration and a licence; `any`, of one file
/// for both devices; `processor`, of one file of the processor alone; and `ext`, of one file and
/// the external data that goes with it.
fn video_registry() -> Registry {
    let mut model = file_json("model.onnx", "", "", "", false);
    model["with"] = json!(["model.onnx_data"]);
    let json = json!({
        "version": 1,
        "mirror": "https://mirror.test/",
        "runtimes": [{
            "id": GPU_RUNTIME, "version": "1.24.4", "title": "ONNX Runtime with DirectML",
            "licence": "MIT",
            "files": [
                {"name": "onnxruntime.dll", "size": null, "sha256": null, "urls": []},
                {"name": "DirectML.dll", "size": null, "sha256": null, "urls": []}
            ]
        }],
        "models": [
            {
                "id": "split", "version": "1", "title": "Split", "licence": "MIT", "vram": 2048,
                "files": [
                    file_json("enc_int8.onnx", "encoder", "cpu", "", false),
                    file_json("enc_fp16.onnx", "encoder", "gpu", "", false),
                    file_json("config.json", "", "", "config", false),
                    file_json("LICENSE", "", "", "licence", false)
                ]
            },
            {
                "id": "any", "version": "1", "title": "Any", "licence": "MIT",
                "files": [file_json("any.onnx", "", "", "", false)]
            },
            {
                "id": "processor", "version": "1", "title": "Processor", "licence": "MIT",
                "devices": "cpu",
                "files": [file_json("processor.onnx", "", "", "", false)]
            },
            {
                "id": "ext", "version": "1", "title": "External", "licence": "MIT",
                "files": [model, file_json("model.onnx_data", "", "", "data", false)]
            }
        ]
    });
    Registry::parse(&json.to_string()).unwrap()
}

/// Write the memo at `memo` to say that `file`, at its size and at its time of change moved by
/// `shift_us`, is of `sha256`.
fn remember(memo: &Path, file: &Path, sha256: &str, shift_us: i64) {
    let metadata = std::fs::metadata(file).unwrap();
    let modified_us = session::modified_us(&metadata).unwrap() + shift_us;
    let mut known = serde_json::Map::new();
    known.insert(
        file.to_string_lossy().into_owned(),
        json!({"size": metadata.len(), "modified_us": modified_us, "sha256": sha256}),
    );
    write(memo, Value::Object(known).to_string().as_bytes());
}

fn names(files: &[&File]) -> Vec<String> {
    files.iter().map(|file| file.name.clone()).collect()
}

// ---------------------------------------------------------------------------------------------
// The registry's new fields.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_fields_of_the_video_models_are_read_and_those_not_given_are_not_written() {
    let mut decoder = file_json("decoder.onnx", "decoder", "cpu", "", false);
    decoder["with"] = json!(["decoder.onnx_data"]);
    decoder["inputs"] = json!([
        {"name": "ids", "type": "i32", "shape": [1, -1], "dims": ["", "length"]},
        {"name": "first", "type": "bool", "shape": [1]}
    ]);
    decoder["cache"] = json!({"layers": 2, "entries": [
        {"past": "past.{layer}", "present": "present.{layer}", "shape": [1, -1, 4], "axis": 1}
    ]});
    let files = [
        decoder,
        file_json("decoder.onnx_data", "", "", "data", false),
        file_json("vocab.json", "", "", "vocabulary", false),
        file_json("config.json", "", "", "config", false),
    ];
    let fields = json!({"vram": 2048, "devices": "cpu"});
    let registry = Registry::parse(&registry_json("m", &fields, &files)).unwrap();
    let entry = registry.model("m").unwrap();
    assert_eq!((entry.vram, entry.devices), (Some(2048), Devices::Cpu));
    let file = entry.file("decoder.onnx").unwrap();
    assert_eq!(
        (file.device, file.graph.as_deref()),
        (Some(Device::Cpu), Some("decoder"))
    );
    assert_eq!(file.with, ["decoder.onnx_data"]);
    assert_eq!(
        (file.inputs[0].element, file.inputs[1].element),
        (Element::I32, Element::Bool)
    );
    assert_eq!(file.inputs[0].dims, ["", "length"]);
    let cache = file.cache.as_ref().unwrap();
    assert_eq!((cache.layers, cache.entries[0].fixed), (2, false));
    let roles: Vec<Option<Role>> = entry.files.iter().map(|file| file.role).collect();
    assert_eq!(
        roles,
        [
            None,
            Some(Role::Data),
            Some(Role::Vocabulary),
            Some(Role::Config)
        ]
    );
    let running: Vec<&str> = entry
        .running_files()
        .map(|file| file.name.as_str())
        .collect();
    assert_eq!(running, ["decoder.onnx"]);
    let read: Vec<bool> = entry.files.iter().map(File::is_read).collect();
    assert_eq!(read, [false, true, true, true]);
    assert_eq!(
        entry.licence_files().count(),
        0,
        "a file that a model reads is no licence"
    );

    // An entry and a file of none of them write none of them, as the photo models are written.
    let plain = model_of(&[file_json("a.onnx", "", "", "", false)]);
    let written = serde_json::to_value(&plain).unwrap();
    for name in ["vram", "devices"] {
        assert_eq!(written.get(name), None, "{name}");
    }
    for name in ["device", "graph", "with", "cache"] {
        assert_eq!(written["files"][0].get(name), None, "{name}");
    }
    assert_eq!(written["files"][0]["inputs"][0].get("dims"), None);
    let migan = serde_json::to_value(Registry::builtin().model("migan").unwrap()).unwrap();
    assert_eq!((migan.get("vram"), migan.get("devices")), (None, None));
    let silero = serde_json::to_value(Registry::builtin().model("silero_vad").unwrap()).unwrap();
    assert_eq!(silero["devices"], "cpu");
}

#[test]
fn a_with_naming_no_file_two_files_of_one_graph_and_device_and_a_cache_not_run_are_refused() {
    let cache = json!({"layers": 1, "entries": [
        {"past": "past.{layer}", "present": "present.{layer}", "shape": [1, -1], "axis": 1}
    ]});
    let mut with = file_json("a.onnx", "", "", "", false);
    with["with"] = json!(["a.onnx_data"]);
    let mut config = file_json("a.json", "", "", "config", false);
    config["cache"] = cache.clone();
    let mut unknown_device = file_json("a.onnx", "g", "", "", false);
    unknown_device["device"] = json!("npu");
    let mut unknown_type = file_json("a.onnx", "", "", "", false);
    unknown_type["inputs"][0]["type"] = json!("f16");
    let mut unknown_role = file_json("a.onnx", "", "", "", false);
    unknown_role["role"] = json!("weights");
    let mut unknown_field = file_json("a.onnx", "", "", "", false);
    unknown_field["cache"] = cache.clone();
    unknown_field["cache"]["entries"][0]["length"] = json!(3);
    let none = json!({});
    let refused = [
        registry_json("m", &none, &[with]),
        registry_json(
            "m",
            &none,
            &[
                file_json("a.onnx", "g", "cpu", "", false),
                file_json("b.onnx", "g", "cpu", "", false),
            ],
        ),
        registry_json(
            "m",
            &none,
            &[
                file_json("a.onnx", "g", "", "", false),
                file_json("b.onnx", "g", "", "", false),
            ],
        ),
        registry_json("m", &none, &[config]),
        registry_json("m", &none, &[unknown_device]),
        registry_json("m", &none, &[unknown_type]),
        registry_json("m", &none, &[unknown_role]),
        registry_json("m", &none, &[unknown_field]),
        registry_json(
            "m",
            &json!({"devices": "tpu"}),
            &[file_json("a.onnx", "", "", "", false)],
        ),
    ];
    for json in &refused {
        assert!(
            matches!(Registry::parse(json), Err(InferError::Corrupt(_))),
            "{json}"
        );
    }

    // A graph of a file for each device and one for both, a with that names a file of the
    // entry and a cache on a file that runs are taken.
    let mut decoder = file_json("d.onnx", "", "", "", false);
    decoder["with"] = json!(["d.onnx_data"]);
    decoder["cache"] = cache;
    let taken = registry_json(
        "m",
        &none,
        &[
            file_json("a.onnx", "g", "cpu", "", false),
            file_json("b.onnx", "g", "gpu", "", false),
            file_json("c.onnx", "g", "", "", false),
            decoder,
            file_json("d.onnx_data", "", "", "data", false),
        ],
    );
    assert!(Registry::parse(&taken).is_ok(), "{taken}");
}

#[test]
fn where_its_sessions_may_run_is_any_device_unless_the_entry_says_one() {
    assert!(Devices::Any.allows(Device::Cpu) && Devices::Any.allows(Device::Gpu));
    assert!(Devices::Cpu.allows(Device::Cpu) && !Devices::Cpu.allows(Device::Gpu));
    assert!(!Devices::Gpu.allows(Device::Cpu) && Devices::Gpu.allows(Device::Gpu));
    assert!(Devices::default().is_any());
    assert!(!Devices::Cpu.is_any());
}

// ---------------------------------------------------------------------------------------------
// Graphs by device, the state by device, pins by device.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_file_of_a_graph_is_the_one_of_the_device_else_the_one_of_both() {
    let entry = model_of(&[
        file_json("enc_int8.onnx", "encoder", "cpu", "", false),
        file_json("enc_fp16.onnx", "encoder", "gpu", "", false),
        file_json("dec.onnx", "decoder", "", "", false),
        file_json("dec_fp16.onnx", "decoder", "gpu", "", false),
        file_json("head_fp16.onnx", "head", "gpu", "", false),
        file_json("model.onnx", "", "", "", false),
        file_json("LICENSE", "", "", "licence", false),
    ]);
    let file_of = |graph: &str, device: Device| {
        entry
            .graph_file(graph, device)
            .map(|file| file.name.as_str())
    };
    assert_eq!(file_of("encoder", Device::Cpu), Some("enc_int8.onnx"));
    assert_eq!(file_of("encoder", Device::Gpu), Some("enc_fp16.onnx"));
    assert_eq!(file_of("decoder", Device::Cpu), Some("dec.onnx"));
    assert_eq!(file_of("decoder", Device::Gpu), Some("dec_fp16.onnx"));
    assert_eq!(file_of("head", Device::Gpu), Some("head_fp16.onnx"));
    assert_eq!(file_of("head", Device::Cpu), None);
    // A file's name is not a graph: the runtime runs it by its name.
    assert_eq!(file_of("model.onnx", Device::Cpu), None);
    assert!(entry.names_devices());
    assert!(!model_of(&[file_json("a.onnx", "", "", "", false)]).names_devices());
}

#[test]
fn an_entry_is_judged_for_a_device_by_its_files_of_that_device_and_of_none_each_required() {
    use State::{Corrupt, Imported, Installed, Missing, Partial, Unpinned};

    // Its files: the encoder of the processor, that of the card, a configuration and a licence.
    let pinned = model_of(&[
        file_json("enc_int8.onnx", "encoder", "cpu", "", true),
        file_json("enc_fp16.onnx", "encoder", "gpu", "", true),
        file_json("config.json", "", "", "config", true),
        file_json("LICENSE", "", "", "licence", true),
    ]);
    for (states, processor, card) in [
        ([Installed, Missing, Installed, Missing], Installed, Missing),
        (
            [Missing, Installed, Installed, Installed],
            Missing,
            Installed,
        ),
        ([Installed, Installed, Missing, Installed], Missing, Missing),
        (
            [Installed, Corrupt, Installed, Installed],
            Installed,
            Corrupt,
        ),
        ([Imported, Missing, Installed, Missing], Imported, Missing),
        ([Partial, Missing, Installed, Missing], Partial, Missing),
        ([Installed, Installed, Partial, Installed], Partial, Partial),
    ] {
        assert_eq!(
            entry_state(&pinned, &states, Device::Cpu),
            processor,
            "{states:?}"
        );
        assert_eq!(
            entry_state(&pinned, &states, Device::Gpu),
            card,
            "{states:?}"
        );
    }
    // The card's file not pinned: nothing of the card can be downloaded, the processor's can.
    let half = model_of(&[
        file_json("enc_int8.onnx", "encoder", "cpu", "", true),
        file_json("enc_fp16.onnx", "encoder", "gpu", "", false),
        file_json("config.json", "", "", "config", true),
        file_json("LICENSE", "", "", "licence", true),
    ]);
    let none = [Missing; 4];
    assert_eq!(entry_state(&half, &none, Device::Cpu), Missing);
    assert_eq!(entry_state(&half, &none, Device::Gpu), Unpinned);
    // A model of a file that it reads: missing while that file is.
    let reads = model_of(&[
        file_json("model.onnx", "", "", "", true),
        file_json("table.csv", "", "", "data", true),
    ]);
    for device in [Device::Cpu, Device::Gpu] {
        assert_eq!(entry_state(&reads, &[Installed, Missing], device), Missing);
        assert_eq!(
            entry_state(&reads, &[Installed, Installed], device),
            Installed
        );
    }
}

#[test]
fn an_entry_is_pinned_for_a_device_by_its_files_of_that_device_and_of_none() {
    let entry = model_of(&[
        file_json("enc_int8.onnx", "encoder", "cpu", "", true),
        file_json("enc_fp16.onnx", "encoder", "gpu", "", false),
        file_json("config.json", "", "", "config", true),
        file_json("LICENSE", "", "", "licence", true),
    ]);
    assert!(entry.pinned_for(Device::Cpu));
    assert!(!entry.pinned_for(Device::Gpu));
    assert!(!entry.pinned());
    // A licence of no device unpinned: no device is.
    let licence = model_of(&[
        file_json("enc_int8.onnx", "encoder", "cpu", "", true),
        file_json("LICENSE", "", "", "licence", false),
    ]);
    assert!(!licence.pinned_for(Device::Cpu));
    assert!(!licence.pinned_for(Device::Gpu));
}

#[test]
fn an_entry_whose_files_name_devices_is_judged_for_the_device_in_force_and_told_for_each() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), video_registry());
    let status = runtime.status("split").unwrap();
    assert_eq!(status.state, State::Unpinned);
    assert_eq!(
        status.by_device,
        Some(ByDevice {
            cpu: State::Unpinned,
            gpu: State::Unpinned
        })
    );
    assert_eq!(runtime.status("any").unwrap().by_device, None);
    for name in ["enc_int8.onnx", "config.json"] {
        runtime
            .import("split", &chosen(dir.path(), name, name.as_bytes()))
            .unwrap();
    }
    // The processor is the device in force: the entry is there for it, though its file for the
    // card was never fetched.
    let status = runtime.status("split").unwrap();
    assert_eq!(status.state, State::Imported);
    assert_eq!(
        status.by_device,
        Some(ByDevice {
            cpu: State::Imported,
            gpu: State::Unpinned
        })
    );
    // Requesting an unavailable runtime leaves the CPU in force. Once the
    // GPU runtime exists, its missing model file must be reported.
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    assert_eq!(runtime.status("split").unwrap().state, State::Imported);
    install_card_library(&runtime, dir.path());
    assert_eq!(runtime.status("split").unwrap().state, State::Unpinned);
}

// ---------------------------------------------------------------------------------------------
// The device of a model, and its graphs run, before any library is loaded.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_device_of_a_model_is_told_before_any_library_loads_by_the_device_wanted_and_its_files() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), video_registry());
    let devices = || ["split", "any", "processor", "nothing"].map(|model| runtime.device_of(model));
    // The processor wanted: every model runs there.
    assert_eq!(devices(), [Device::Cpu; 4]);
    // The card wanted, its runtime not installed: still the processor.
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    assert_eq!(devices(), [Device::Cpu; 4]);
    // Its runtime installed (by hand: nothing is loaded): a model of both devices goes to the
    // card; one of the processor alone, and one whose file for the card is not installed, stay.
    install_card_library(&runtime, dir.path());
    assert_eq!(
        devices(),
        [Device::Cpu, Device::Gpu, Device::Cpu, Device::Cpu]
    );
    // Its file for the card installed, it goes there too.
    let card = chosen(dir.path(), "enc_fp16.onnx", b"the encoder for the card");
    runtime.import("split", &card).unwrap();
    assert_eq!(
        devices(),
        [Device::Gpu, Device::Gpu, Device::Cpu, Device::Cpu]
    );
    assert_eq!(runtime.state().loaded, None);
}

#[test]
fn a_model_is_ready_by_its_files_for_the_device_it_runs_on_whatever_the_device_in_force() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), video_registry());
    assert!(!runtime.ready("split"));
    for name in ["enc_int8.onnx", "config.json"] {
        runtime
            .import("split", &chosen(dir.path(), name, name.as_bytes()))
            .unwrap();
    }
    assert!(runtime.ready("split"));
    // The card wanted and its runtime installed: the entry is not there for the card, the
    // device in force, but its file for the card is not installed, so it runs on the processor,
    // where it is ready.
    assert_eq!(runtime.set_wanted(Device::Gpu), Ok(false));
    install_card_library(&runtime, dir.path());
    assert_eq!(runtime.status("split").unwrap().state, State::Unpinned);
    assert_eq!(runtime.device_of("split"), Device::Cpu);
    assert!(runtime.ready("split"));
    assert!(!runtime.ready("any"));
    assert!(!runtime.ready("nothing"));
}

#[test]
fn a_graph_or_a_file_of_a_model_that_is_not_there_is_refused_before_anything_is_loaded() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), video_registry());
    let go = Cancel::new();
    for graph in ["encoder", "enc_int8.onnx", "head", "config.json", "LICENSE"] {
        let ran = runtime.run("split", graph, Vec::new(), &go);
        assert!(
            matches!(ran, Err(InferError::Missing(_))),
            "{graph}: {ran:?}"
        );
    }
    let fixed = runtime.run_with("split", "encoder", &[("frames", 3000)], Vec::new(), &go);
    assert!(matches!(fixed, Err(InferError::Missing(_))), "{fixed:?}");
    assert!(matches!(
        runtime.stepper("split", "encoder"),
        Err(InferError::Missing(_))
    ));
    let stop = Cancel::new();
    stop.cancel();
    assert_eq!(
        runtime.run_with("split", "encoder", &[("frames", 3000)], Vec::new(), &stop),
        Err(InferError::Cancelled)
    );
    runtime.trim();
    assert_eq!(runtime.state().loaded, None);
    assert!(!runtime.is_loaded("split"));
    let memory = runtime.memory();
    assert_eq!((memory.models, memory.gpu_models), (0, 0));
}

#[test]
fn a_file_taken_in_is_the_one_of_its_name_and_names_the_files_that_go_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), video_registry());
    let target = |name: &str| runtime.import_target("ext", Path::new(name)).unwrap();
    assert_eq!(target("model.onnx").with, ["model.onnx_data"]);
    assert_eq!(target("MODEL.ONNX_DATA").name, "model.onnx_data");
    // A name of its own: the entry's one file that runs.
    assert_eq!(target("weights.onnx").name, "model.onnx");
    assert!(matches!(
        runtime.import_target("nothing", Path::new("model.onnx")),
        Err(InferError::Missing(_))
    ));
}

#[test]
fn external_weights_are_checked_before_a_graph_or_stepper_can_load_the_runtime() {
    let dir = tempfile::tempdir().unwrap();
    let mut graph = file_json("model.onnx", "", "", "", true);
    graph["with"] = json!(["model.onnx_data"]);
    let data = file_json("model.onnx_data", "", "", "data", true);
    let registry = Registry::parse(&registry_json("ext", &json!({}), &[graph, data])).unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), registry);
    let entry = runtime.registry().model("ext").unwrap();
    let model = runtime.paths().file(Kind::Model, entry, "model.onnx");
    let weights = runtime.paths().file(Kind::Model, entry, "model.onnx_data");
    write(&model, b"model.onnx");
    let go = Cancel::new();
    let missing = InferError::Missing("model.onnx_data of ext".into());
    assert_eq!(
        runtime.run("ext", "model.onnx", Vec::new(), &go),
        Err(missing.clone())
    );
    assert_eq!(runtime.stepper("ext", "model.onnx").unwrap_err(), missing);
    write(&weights, b"corrupt external weights");
    let corrupt = InferError::Corrupt("model.onnx_data of ext".into());
    assert_eq!(
        runtime.run("ext", "model.onnx", Vec::new(), &go),
        Err(corrupt.clone())
    );
    assert_eq!(runtime.stepper("ext", "model.onnx").unwrap_err(), corrupt);
    assert_eq!(runtime.state().loaded, None);
}

// ---------------------------------------------------------------------------------------------
// Sessions by the dimensions they fix, admission and idle unloading.
// ---------------------------------------------------------------------------------------------

#[test]
fn a_session_is_kept_by_its_model_its_file_and_the_dimensions_it_fixes_in_any_order() {
    let fixed = key("m", "f.onnx", &[("width", 768), ("height", 512)]);
    assert_eq!(
        fixed,
        key("m", "f.onnx", &[("height", 512), ("width", 768)])
    );
    assert_eq!(
        fixed.2,
        [("height".to_owned(), 512), ("width".to_owned(), 768)]
    );
    assert_ne!(fixed, key("m", "f.onnx", &[]));
    assert_ne!(
        fixed,
        key("m", "f.onnx", &[("height", 512), ("width", 512)])
    );
    assert_ne!(
        fixed,
        key("m", "g.onnx", &[("height", 512), ("width", 768)])
    );
    assert_ne!(key("m", "f.onnx", &[]), key("n", "f.onnx", &[]));
}

#[test]
fn a_model_is_let_onto_the_card_as_it_is_once_idle_models_are_let_go_oldest_first_or_not_at_all() {
    const MIB: u64 = 1 << 20;
    let start = Instant::now();
    let resident = |model: &str, vram_mib: u64, used_s: u64, busy: bool| Resident {
        model: model.to_owned(),
        vram: vram_mib * MIB,
        used: start + Duration::from_secs(used_s),
        busy,
    };
    let card = |used_mib: u64, budget_mib: u64| {
        Some(CardMemory {
            used: used_mib * MIB,
            budget: budget_mib * MIB,
        })
    };
    // What a model is taken to need: its card memory, else 512 MiB, and 512 MiB beside.
    assert_eq!(DEFAULT_VRAM + VRAM_MARGIN, 1 << 30);
    assert_eq!(
        admit(1024 * MIB, card(1000, 4096), &[], false),
        Admission::Fits
    );
    // A card whose memory cannot be read is taken to fit.
    assert_eq!(admit(u64::MAX, None, &[], false), Admission::Fits);
    // 596 MiB free: the idle residents let go, the least recently used first; a busy one never.
    let residents = [
        resident("b", 1024, 20, false),
        resident("a", 1024, 10, false),
        resident("busy", 4096, 0, true),
    ];
    assert_eq!(
        admit(1500 * MIB, card(3500, 4096), &residents, false),
        Admission::Unload(vec!["a".to_owned()])
    );
    assert_eq!(
        admit(2500 * MIB, card(3500, 4096), &residents, false),
        Admission::Unload(vec!["a".to_owned(), "b".to_owned()])
    );
    assert_eq!(
        admit(3000 * MIB, card(3500, 4096), &residents, false),
        Admission::Processor
    );
    // A card used beyond what the system lets this process use has nothing free.
    assert_eq!(admit(1, card(5000, 4096), &[], false), Admission::Processor);
    assert_eq!(problem::VRAM, "vram");
}

#[test]
fn where_the_cards_memory_is_the_processors_a_model_that_does_not_fit_stays_on_the_card() {
    const MIB: u64 = 1 << 20;
    let start = Instant::now();
    let resident = |model: &str, vram_mib: u64, used_s: u64, busy: bool| Resident {
        model: model.to_owned(),
        vram: vram_mib * MIB,
        used: start + Duration::from_secs(used_s),
        busy,
    };
    // Unified memory of 16 GB, of which this process uses 12 GiB: 4 GiB may still be used.
    let card = |used_mib: u64, budget_mib: u64| {
        Some(CardMemory {
            used: used_mib * MIB,
            budget: budget_mib * MIB,
        })
    };
    let unified = card(12 * 1024, 16 * 1024);
    let residents = [
        resident("b", 2048, 20, false),
        resident("a", 2048, 10, false),
        resident("busy", 4096, 0, true),
    ];
    // What fits, and what fits once the idle are let go, is as on a card of its own.
    assert_eq!(
        admit(3 * 1024 * MIB, unified, &residents, true),
        Admission::Fits
    );
    assert_eq!(
        admit(5 * 1024 * MIB, unified, &residents, true),
        Admission::Unload(vec!["a".to_owned()])
    );
    // What does not fit even then lets every idle one go, oldest first, and stays on the card:
    // on the processor it would take as much of the same memory. A busy one is never let go.
    assert_eq!(
        admit(10 * 1024 * MIB, unified, &residents, true),
        Admission::Anyway(vec!["a".to_owned(), "b".to_owned()])
    );
    assert_eq!(
        admit(1, card(5000, 4096), &[], true),
        Admission::Anyway(vec![])
    );
    // A memory that cannot be read is taken to fit, shared or not.
    assert_eq!(admit(u64::MAX, None, &residents, true), Admission::Fits);
    // The memory is shared on macOS alone: elsewhere the model goes to the processor.
    assert_eq!(SHARED_MEMORY, cfg!(target_os = "macos"));
}

#[test]
fn a_session_is_kept_while_it_is_held_or_until_no_one_used_it_for_five_minutes() {
    assert_eq!(IDLE, Duration::from_mins(5));
    let used = Instant::now();
    let a_second = Duration::from_secs(1);
    let before_idle = (used + IDLE).checked_sub(a_second).unwrap();
    assert!(still_kept(false, used, before_idle, IDLE));
    assert!(!still_kept(false, used, used + IDLE, IDLE));
    assert!(still_kept(true, used, used + IDLE * 2, IDLE));
    // A time before its use (another thread's clock read first) keeps it.
    assert!(still_kept(false, used + a_second, used, IDLE));
}

// ---------------------------------------------------------------------------------------------
// The files that a model reads, and the memo of the files hashed.
// ---------------------------------------------------------------------------------------------

/// The configuration of the model of `reading_registry`, which pins it.
const CONFIG: &[u8] = b"{\"layers\": 4}";

/// The vocabulary of the model of `reading_registry`, which pins nothing of it.
const VOCAB: &[u8] = b"{\"a\": 0}";

/// A registry of the model `d`: a file that runs and a licence pinned to the digests of their
/// names, a configuration pinned to that of `CONFIG` with its size, and a vocabulary not pinned.
fn reading_registry() -> Registry {
    let mut config = file_json("config.json", "", "", "config", false);
    config["sha256"] = json!(sha256_of(CONFIG));
    config["size"] = json!(CONFIG.len());
    let files = [
        file_json("d.onnx", "", "", "", true),
        config,
        file_json("vocab.json", "", "", "vocabulary", false),
        file_json("LICENSE", "", "", "licence", true),
    ];
    let json = registry_json("d", &json!({}), &files);
    Registry::parse(&json).unwrap()
}

#[test]
fn a_file_that_a_model_reads_is_given_only_where_it_is_there_and_of_the_sha256_it_is_known_by() {
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::with_registry(paths_in(dir.path()), reading_registry());
    let entry = runtime.registry().model("d").unwrap();
    let config = runtime.paths().file(Kind::Model, entry, "config.json");
    assert!(matches!(
        runtime.data_file("d", "config.json"),
        Err(InferError::Missing(_))
    ));
    write(&config, b"{\"layers\": 4, \"and\": \"more\"}");
    assert!(matches!(
        runtime.data_file("d", "config.json"),
        Err(InferError::Corrupt(_))
    ));
    write(&config, CONFIG);
    assert_eq!(runtime.data_file("d", "config.json"), Ok(config));
    // Put in place by hand, a file that nothing pins cannot be checked; imported, it can.
    let vocab = runtime.paths().file(Kind::Model, entry, "vocab.json");
    write(&vocab, VOCAB);
    assert!(matches!(
        runtime.data_file("d", "vocab.json"),
        Err(InferError::Unpinned(_))
    ));
    runtime
        .import("d", &chosen(dir.path(), "vocab.json", VOCAB))
        .unwrap();
    assert_eq!(runtime.data_file("d", "vocab.json"), Ok(vocab));
    // A file that runs, a licence, a file the entry does not have and a model not known are not
    // files that a model reads.
    for (model, name) in [
        ("d", "d.onnx"),
        ("d", "LICENSE"),
        ("d", "merges.txt"),
        ("nothing", "config.json"),
    ] {
        assert!(
            matches!(runtime.data_file(model, name), Err(InferError::Missing(_))),
            "{model} {name}"
        );
    }
}

#[test]
fn the_memo_is_believed_at_the_size_and_time_it_names_and_a_file_of_another_size_is_hashed_again() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("model.onnx");
    let memo = dir.path().join(HASHES);
    write(&file, b"the bytes of a model");
    let remembered = "ab".repeat(32);
    remember(&memo, &file, &remembered, 0);
    assert_eq!(
        Checks::with_memo(memo.clone()).sha256(&file),
        Ok(remembered)
    );
    let longer: &[u8] = b"the bytes of a model, and more of them";
    write(&file, longer);
    let found = sha256_of(longer);
    assert_eq!(
        Checks::with_memo(memo.clone()).sha256(&file),
        Ok(found.clone())
    );
    // What was hashed is remembered in the memo.
    let written: Value = serde_json::from_slice(&std::fs::read(&memo).unwrap()).unwrap();
    assert_eq!(written[&*file.to_string_lossy()]["sha256"], found);
    // A memo that is not one is no memo: the file is hashed.
    write(&memo, b"not a memo");
    assert_eq!(Checks::with_memo(memo).sha256(&file), Ok(sha256_of(longer)));
}

#[test]
fn the_memo_of_a_data_root_that_an_older_version_named_otherwise_is_of_the_files_renamed_with_it() {
    let dir = tempfile::tempdir().unwrap();
    let former = dir.path().join("Columbina");
    let current = dir.path().join("Clavilux");
    let bytes: &[u8] = b"the bytes of a model";
    write(&former.join("models").join("m").join("model.onnx"), bytes);
    let remembered = "ab".repeat(32);
    let memo = former.join(HASHES);
    remember(
        &memo,
        &former.join("models").join("m").join("model.onnx"),
        &remembered,
        0,
    );
    // The folder renamed, as the program that the user starts renames it.
    std::fs::rename(&former, &current).unwrap();
    let file = current.join("models").join("m").join("model.onnx");
    let memo = current.join(HASHES);
    let moved = Checks::with_memo_moved(memo.clone(), Some((&former, &current)));
    assert_eq!(moved.sha256(&file), Ok(remembered));
    // Without the former name it is hashed.
    assert_eq!(Checks::with_memo(memo).sha256(&file), Ok(sha256_of(bytes)));
}

#[test]
fn a_runtime_started_again_believes_the_memo_of_a_file_while_its_size_and_time_are_as_named() {
    let dir = tempfile::tempdir().unwrap();
    let paths = paths_in(dir.path());
    assert_eq!(
        paths.hashes(),
        absolute(&dir.path().join("ai")).join(HASHES)
    );
    // A model pinned to the digest of other bytes than its file holds, its size not pinned.
    let mut held = file_json("h.onnx", "", "", "", false);
    held["sha256"] = json!(sha256_of(b"the bytes pinned"));
    let json = registry_json("h", &json!({}), &[held]);
    let registry = Registry::parse(&json).unwrap();
    let entry = registry.model("h").unwrap();
    let file = paths.file(Kind::Model, entry, "h.onnx");
    write(&file, b"the bytes held");
    let first = Runtime::with_registry(paths.clone(), registry.clone());
    assert_eq!(first.status("h").unwrap().state, State::Corrupt);
    let memo: Value = serde_json::from_slice(&std::fs::read(paths.hashes()).unwrap()).unwrap();
    assert_eq!(
        memo[&*file.to_string_lossy()]["sha256"],
        sha256_of(b"the bytes held")
    );
    // The memo says that the file is of the digest pinned at its size and time: believed.
    remember(&paths.hashes(), &file, &sha256_of(b"the bytes pinned"), 0);
    let started = Runtime::with_registry(paths.clone(), registry.clone());
    assert_eq!(started.status("h").unwrap().state, State::Installed);
    // At another time of change, the file is hashed again.
    remember(
        &paths.hashes(),
        &file,
        &sha256_of(b"the bytes pinned"),
        -1_000_000,
    );
    let again = Runtime::with_registry(paths.clone(), registry);
    assert_eq!(again.status("h").unwrap().state, State::Corrupt);
    // A check asked for again forgets what is known of the entry's files.
    assert_eq!(started.verify("h").unwrap().state, State::Corrupt);
}

// ---------------------------------------------------------------------------------------------
// The cache of a decoder.
// ---------------------------------------------------------------------------------------------

#[test]
fn the_entries_of_a_cache_are_named_for_each_layer_in_turn() {
    let cache = CacheSpec {
        layers: 2,
        entries: vec![
            CacheEntry {
                past: "past_key_values.{layer}.key".to_owned(),
                present: "present.{layer}.key".to_owned(),
                shape: vec![1, 8, -1, 128],
                axis: 2,
                fixed: false,
            },
            CacheEntry {
                past: "past_key_values.{layer}.encoder.value".to_owned(),
                present: "present.{layer}.encoder.value".to_owned(),
                shape: vec![1, 20, 1500, 64],
                axis: 2,
                fixed: true,
            },
        ],
    };
    let expanded = expand(&cache).unwrap();
    let named: Vec<(&str, &str, bool)> = expanded
        .iter()
        .map(|entry| (entry.past.as_str(), entry.present.as_str(), entry.fixed))
        .collect();
    assert_eq!(
        named,
        [
            ("past_key_values.0.key", "present.0.key", false),
            (
                "past_key_values.0.encoder.value",
                "present.0.encoder.value",
                true
            ),
            ("past_key_values.1.key", "present.1.key", false),
            (
                "past_key_values.1.encoder.value",
                "present.1.encoder.value",
                true
            ),
        ]
    );
    assert_eq!((expanded[0].axis, expanded[0].shape.len()), (2, 4));
    // An axis that is not one of its dimensions.
    let wrong = CacheSpec {
        layers: 1,
        entries: vec![CacheEntry {
            axis: 4,
            ..cache.entries[0].clone()
        }],
    };
    assert!(matches!(expand(&wrong), Err(InferError::Corrupt(_))));
}

#[test]
fn the_past_of_a_first_step_is_of_length_0_along_its_axis_and_the_rest_of_its_shape() {
    let entry = |shape: Vec<i64>, axis: usize| Layered {
        past: "past".to_owned(),
        present: "present".to_owned(),
        shape,
        axis,
        fixed: false,
    };
    assert_eq!(
        first_shape(&entry(vec![1, 8, -1, 128], 2)).unwrap(),
        [1, 8, 0, 128]
    );
    assert_eq!(
        first_shape(&entry(vec![1, 20, 1500, 64], 2)).unwrap(),
        [1, 20, 0, 64]
    );
    assert!(matches!(
        first_shape(&entry(vec![-1, 8, -1, 128], 2)),
        Err(InferError::Corrupt(_))
    ));
}

#[test]
fn the_inputs_of_a_step_are_bound_by_the_names_declared_else_by_position() {
    let spec = |name: &str| TensorSpec {
        name: name.to_owned(),
        element: Element::I64,
        shape: vec![1, -1],
        layout: None,
        range: None,
        dims: Vec::new(),
    };
    let free: Vec<String> = ["input_ids", "encoder_hidden_states", "use_cache_branch"]
        .map(str::to_owned)
        .to_vec();
    let declared = [
        spec("use_cache_branch"),
        spec("input_ids"),
        spec("encoder_hidden_states"),
    ];
    assert_eq!(
        bound_names(&declared, &free).unwrap(),
        ["use_cache_branch", "input_ids", "encoder_hidden_states"]
    );
    let others = [spec("a"), spec("b"), spec("c")];
    assert_eq!(bound_names(&others, &free).unwrap(), free);
    assert_eq!(bound_names(&[], &free).unwrap(), free);
    assert!(matches!(
        bound_names(&[spec("a")], &free),
        Err(InferError::Run(_))
    ));
}

// ---------------------------------------------------------------------------------------------
// Tensors.
// ---------------------------------------------------------------------------------------------

#[test]
fn integers_of_32_bits_and_booleans_are_inputs_and_outputs_of_their_own() {
    let ids = Input::I32 {
        shape: vec![1, 2],
        data: vec![7, 8],
    };
    assert_eq!(
        (ids.shape(), ids.element(), ids.samples()),
        ([1_usize, 2].as_slice(), Element::I32, 2)
    );
    let first = Input::Bool {
        shape: vec![1],
        data: vec![true],
    };
    assert_eq!((first.element(), first.samples()), (Element::Bool, 1));
    let lengths = Output {
        name: "lengths".to_owned(),
        shape: vec![2],
        data: OutputData::I32(vec![3, 4]),
    };
    assert_eq!(lengths.i32(), Ok([3, 4].as_slice()));
    assert!(matches!(lengths.bool(), Err(InferError::Run(_))));
    assert!(matches!(lengths.i64(), Err(InferError::Run(_))));
    let seen = Output {
        name: "seen".to_owned(),
        shape: vec![2],
        data: OutputData::Bool(vec![true, false]),
    };
    assert_eq!(seen.bool(), Ok([true, false].as_slice()));
    assert!(matches!(seen.i32(), Err(InferError::Run(_))));
}

#[test]
fn items_stacked_into_a_batch_come_apart_again_each_with_its_own_samples() {
    let items = [
        vec![1.0, 2.0, 3.0],
        vec![4.0, 5.0],
        vec![6.0, 7.0, 8.0, 9.0],
    ];
    let batch = batched(&items, &[3]);
    assert_eq!(
        batch,
        Input::F32 {
            shape: vec![3, 3],
            data: vec![1.0, 2.0, 3.0, 4.0, 5.0, 0.0, 6.0, 7.0, 8.0],
        }
    );
    let Input::F32 { shape, data } = batch else {
        panic!("floats");
    };
    let output = Output {
        name: "y".to_owned(),
        shape: shape
            .iter()
            .map(|&size| i64::try_from(size).unwrap())
            .collect(),
        data: OutputData::F32(data),
    };
    let parts = unbatched(&output);
    assert_eq!(parts.len(), 3);
    assert_eq!(
        parts[1],
        Output {
            name: "y".to_owned(),
            shape: vec![3],
            data: OutputData::F32(vec![4.0, 5.0, 0.0]),
        }
    );
    // An output of no dimension gives nothing; a batch whose last item is cut short gives its
    // whole ones.
    let single = Output {
        name: "s".to_owned(),
        shape: Vec::new(),
        data: OutputData::F32(vec![1.0]),
    };
    assert_eq!(unbatched(&single), [] as [Output; 0]);
    let short = Output {
        name: "t".to_owned(),
        shape: vec![2, 2],
        data: OutputData::I32(vec![1, 2, 3]),
    };
    assert_eq!(
        unbatched(&short),
        [Output {
            name: "t".to_owned(),
            shape: vec![2],
            data: OutputData::I32(vec![1, 2]),
        }]
    );
    let seen = Output {
        name: "f".to_owned(),
        shape: vec![2, 1],
        data: OutputData::Bool(vec![true, false]),
    };
    assert_eq!(unbatched(&seen)[1].bool(), Ok([false].as_slice()));
}

// ---------------------------------------------------------------------------------------------
// The registry as built (`models.json`).
// ---------------------------------------------------------------------------------------------

#[test]
fn the_registry_as_built_holds_every_video_model_with_its_devices_memory_and_licence_texts() {
    let registry = Registry::parse(include_str!("models.json")).unwrap();
    // Built for this system: its models, and the GPU runtime of `DirectML` on Windows alone.
    let built = Registry::builtin();
    assert_eq!(built.models, registry.models);
    let runtimes: Vec<&str> = built
        .runtimes
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    let here: &[&str] = if cfg!(windows) { &[GPU_RUNTIME] } else { &[] };
    assert_eq!(runtimes, here);
    assert_eq!(registry.models.len(), PHOTO_MODELS + VIDEO.len());
    let ids: Vec<&str> = registry.models[PHOTO_MODELS..]
        .iter()
        .map(|entry| entry.id.as_str())
        .collect();
    let expected: Vec<&str> = VIDEO.iter().map(|video| video.id).collect();
    assert_eq!(ids, expected);
    for video in &VIDEO {
        let entry = registry.model(video.id).unwrap();
        assert_eq!(entry.devices, video.devices, "{}", video.id);
        assert_eq!(entry.memory, Some(video.memory_mib << 20), "{}", video.id);
        assert_eq!(
            entry.vram,
            video.vram_mib.map(|mib| mib << 20),
            "{}",
            video.id
        );
        let licences: Vec<&str> = entry
            .licence_files()
            .map(|file| file.name.as_str())
            .collect();
        assert_eq!(licences, video.licences, "{}", video.id);
        assert_eq!(entry.version, "1", "{}", video.id);
        assert_ne!(entry.title, "", "{}", video.id);
        assert!(
            entry.source.is_some() && entry.notice.is_some(),
            "{}",
            video.id
        );
    }
    for id in CONVERTED {
        let notice = registry.model(id).unwrap().notice.clone().unwrap();
        assert!(notice.contains("by the Clavilux project"), "{id}: {notice}");
    }
}

#[test]
fn every_purpose_of_the_registry_is_a_kind_of_the_video_jobs_or_one_of_the_photo_jobs() {
    let registry = Registry::builtin();
    for entry in &registry.models {
        assert_ne!(entry.purpose, [] as [String; 0], "{}", entry.id);
        for purpose in &entry.purpose {
            let known = if let Some(kind) = purpose.strip_prefix("video:") {
                VIDEO_KINDS.contains(&kind)
            } else {
                PHOTO_PURPOSES.contains(&purpose.as_str())
            };
            assert!(known, "{}: {purpose}", entry.id);
        }
    }
    let purposes = |id: &str| registry.model(id).unwrap().purpose.clone();
    for video in &VIDEO {
        let all_of_video = purposes(video.id)
            .iter()
            .all(|purpose| purpose.starts_with("video:"));
        assert!(all_of_video, "{}", video.id);
    }
    // The photo models that video features run name them (§8.2); People's faces are YuNet's.
    assert_eq!(
        purposes("blazeface_full"),
        [
            "analyze",
            "beauty",
            "skin",
            "blemishes",
            "video:smart_switch",
            "video:reframe",
            "video:face_track"
        ]
    );
    assert_eq!(
        purposes("face_mesh"),
        [
            "analyze",
            "beauty",
            "skin",
            "blemishes",
            "video:smart_switch",
            "video:parts",
            "video:face_track"
        ]
    );
    assert_eq!(
        purposes("pose_full"),
        [
            "analyze",
            "beauty",
            "skin",
            "blemishes",
            "video:reframe",
            "video:parts"
        ]
    );
    assert_eq!(
        purposes("selfie_multiclass"),
        [
            "people",
            "analyze",
            "beauty",
            "skin",
            "blemishes",
            "video:parts"
        ]
    );
    assert_eq!(purposes("migan"), ["remove", "video:object_removal"]);
    assert_eq!(purposes("birefnet_lite"), ["subject", "video:reframe"]);
    assert_eq!(purposes("efficientsam_ti"), ["object", "sky", "remove"]);
    assert_eq!(purposes("yunet"), ["video:people"]);
    assert_eq!(purposes("sface"), ["video:people"]);
}

#[test]
fn every_graph_of_a_video_model_has_a_file_for_each_of_its_devices_and_each_decoder_its_cache() {
    let registry = Registry::builtin();
    for entry in registry.models.iter().filter(|entry| entry.names_devices()) {
        let graphs: BTreeSet<&str> = entry
            .files
            .iter()
            .filter_map(|file| file.graph.as_deref())
            .collect();
        assert_ne!(graphs.len(), 0, "{}", entry.id);
        for graph in graphs {
            for device in [Device::Cpu, Device::Gpu] {
                let file = entry.graph_file(graph, device);
                assert!(
                    file.is_some_and(|file| file.is_for(device)) || !entry.devices.allows(device),
                    "{} {graph} {device:?}",
                    entry.id
                );
            }
        }
    }
    let cache = |id: &str, device: Device| {
        registry
            .model(id)
            .unwrap()
            .graph_file("decoder", device)
            .unwrap()
            .cache
            .clone()
            .unwrap()
    };
    for device in [Device::Cpu, Device::Gpu] {
        let qwen = expand(&cache("qwen3_asr_06b", device)).unwrap();
        assert_eq!(qwen.len(), 56);
        assert_eq!(
            (qwen[1].past.as_str(), qwen[55].present.as_str()),
            ("past_key_values.0.value", "present.27.value")
        );
        let whisper = expand(&cache("whisper_large_v3_turbo", device)).unwrap();
        let fixed = whisper.iter().filter(|entry| entry.fixed).count();
        assert_eq!((whisper.len(), fixed), (16, 8));
        assert_eq!(
            (whisper[2].past.as_str(), whisper[2].fixed),
            ("past_key_values.0.encoder.key", true)
        );
        assert_eq!(first_shape(&whisper[2]).unwrap(), [1, 20, 0, 64]);
    }
    // Their inputs besides the cache, in the order the decoding loops give them.
    let whisper = registry
        .model("whisper_large_v3_turbo")
        .unwrap()
        .graph_file("decoder", Device::Gpu)
        .unwrap();
    let inputs: Vec<(&str, Element)> = whisper
        .inputs
        .iter()
        .map(|spec| (spec.name.as_str(), spec.element))
        .collect();
    assert_eq!(
        inputs,
        [
            ("input_ids", Element::I64),
            ("encoder_hidden_states", Element::F32),
            ("use_cache_branch", Element::Bool)
        ]
    );
    let files: Vec<&File> = ["encoder", "embed", "decoder"]
        .iter()
        .map(|graph| {
            registry
                .model("qwen3_asr_06b")
                .unwrap()
                .graph_file(graph, Device::Gpu)
                .unwrap()
        })
        .collect();
    assert_eq!(
        names(&files),
        [
            "encoder_fp16.onnx",
            "embed_tokens_fp16.onnx",
            "decoder_fp16.onnx"
        ]
    );
}

#[test]
fn every_file_that_runs_declares_its_tensors_naming_only_the_dimensions_that_are_not_fixed() {
    for entry in &Registry::builtin().models {
        for file in &entry.files {
            let tensors = file.inputs.len() + file.outputs.len();
            if file.is_running() {
                assert_ne!(file.inputs.len(), 0, "{} {}", entry.id, file.name);
                assert_ne!(file.outputs.len(), 0, "{} {}", entry.id, file.name);
            } else {
                assert_eq!(tensors, 0, "{} {}", entry.id, file.name);
            }
            for spec in file.inputs.iter().chain(&file.outputs) {
                let named = spec.dims.is_empty()
                    || (spec.dims.len() == spec.shape.len()
                        && spec
                            .dims
                            .iter()
                            .zip(&spec.shape)
                            .all(|(name, size)| name.is_empty() || *size == -1));
                assert!(named, "{} {} {}", entry.id, file.name, spec.name);
            }
        }
    }
}

#[test]
fn every_file_is_fetched_from_the_mirror_first_then_from_hugging_face_or_github_alone() {
    let registry = Registry::builtin();
    for entry in &registry.models {
        for file in &entry.files {
            for url in file.urls.iter().skip(1) {
                assert!(
                    url.starts_with("https://huggingface.co/")
                        || url.starts_with("https://github.com/"),
                    "{url}"
                );
            }
        }
    }
    let second = |id: &str, name: &str| {
        registry
            .model(id)
            .unwrap()
            .file(name)
            .unwrap()
            .urls
            .get(1)
            .cloned()
    };
    assert_eq!(
        second("whisper_large_v3_turbo", "decoder_model_merged_fp16.onnx").as_deref(),
        Some(
            "https://huggingface.co/onnx-community/whisper-large-v3-turbo_timestamped/resolve/\
             b3f77bf9a8c4d5ea3415827033d1ffea7955fd9a/onnx/decoder_model_merged_fp16.onnx"
        )
    );
    assert_eq!(
        second("campplus_zh_en", "campplus_zh_en_16k.onnx").as_deref(),
        Some(
            "https://github.com/k2-fsa/sherpa-onnx/releases/download/speaker-recongition-models/\
             3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx"
        )
    );
    assert_eq!(
        second("da2_small", "model.onnx").as_deref(),
        Some(
            "https://huggingface.co/onnx-community/depth-anything-v2-small/resolve/main/\
             onnx/model.onnx"
        )
    );
    // What the author converts, and what OpenCV Zoo publishes, are on the mirror alone.
    assert_eq!(second("qwen3_asr_06b", "decoder_fp16.onnx"), None);
    assert_eq!(second("yunet", "face_detection_yunet_2023mar.onnx"), None);
    assert_eq!(second("vda_small", "vda_vits_head_T32_37x65.onnx"), None);
}

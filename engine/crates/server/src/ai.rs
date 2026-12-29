//! The runtime of inference and the models that it runs, as the clients see them (§12.5 of the
//! photo tiers spec; `PROTOCOL.md`, Inference): `ai.models` tells what is installed and loaded,
//! and why a model cannot run where it cannot; `ai.configure` keeps the device wanted;
//! `ai.import` takes in a file that the user chose; `ai.remove` deletes the files of a model;
//! `ai.verify` checks a download that the desktop's main process put in place. Each change is told
//! to every client (`ai.changed`), which asks `ai.models` again.
//!
//! The engine has no client of the web. The desktop's main process downloads the files of the
//! registry into the folder of AI (`%LOCALAPPDATA%\Clavilux` on Windows, `CLAVILUX_AI_HOME` in
//! the tests) at the paths that `ai.models` names, each through its part, and then asks
//! `ai.verify`. Where each file is kept and how it is checked is `clavilux_infer`'s (its paths,
//! its registry, its runtime); this module reads what is asked, answers it and tells it.
//!
//! A file is checked by its SHA-256, once for each size and time of change, which for a model of
//! hundreds of megabytes takes a second or two, and a file taken in is copied whole: so all of
//! it is done on a thread of its own, never on the threads that read the connections, and one
//! change of the folder of AI at a time.
//!
//! What the video models add (§8.1 of the video AI spec): the runtime tells the graphics card
//! that its sessions on the GPU are made on (`adapter`) and what those take of it
//! (`memory.gpu_models`), and why a model runs on the processor where the card's memory is full
//! (problem `vram`); an entry whose files name devices tells its state for each (`by_device`);
//! and a file taken in brings the files that go with it (its `with`, external data) from beside
//! it, or is refused (`with_missing`).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use clavilux_infer::registry::{self, Entry, File};
use clavilux_infer::{Device, EntryStatus, InferError, Memory, Runtime, RuntimeState};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Kind, Reply};

/// One change of the folder of AI at a time in this engine: an import copies a file through its
/// part and renames it into place, a removal deletes the files of an entry, and two of them must
/// not meet on the files of one entry.
static CHANGING: Mutex<()> = Mutex::new(());

/// Whether `method` is one of this module's.
pub fn is_method(method: &str) -> bool {
    matches!(
        method,
        "ai.models" | "ai.configure" | "ai.import" | "ai.remove" | "ai.verify"
    )
}

/// The params of `ai.configure`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Configure {
    device: Device,
}

/// The params of `ai.import`: a model or a runtime by its id, and the file chosen in the dialog
/// of the system.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    model: String,
    path: PathBuf,
}

/// The params of `ai.remove` and `ai.verify`: a model or a runtime by its id.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Named {
    model: String,
}

/// `ai.models`, `ai.configure`, `ai.import`, `ai.remove` and `ai.verify`.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let runtime = Arc::clone(engine.ai());
    let result = match method {
        "ai.models" => {
            rpc::no_params(method, params)?;
            let models = blocking(move || Ok(listing(&runtime))).await?;
            // Nothing is changed: no one is told.
            return Ok(answer(connection, id, &models));
        }
        "ai.configure" => {
            let asked: Configure = rpc::params(method, r#"{"device": "cpu" | "gpu"}"#, params)?;
            blocking(move || configure(&runtime, asked.device)).await?
        }
        "ai.import" => {
            struct Stop(clavilux_infer::Cancel);
            impl Drop for Stop {
                fn drop(&mut self) {
                    self.0.cancel();
                }
            }
            only_the_desktop(kind, method)?;
            let asked: Import = rpc::params(
                method,
                r#"{"model": "migan", "path": "C:/Models/migan_pipeline_v2.onnx"}"#,
                params,
            )?;
            let stop = Stop(clavilux_infer::Cancel::new());
            let cancel = stop.0.clone();
            let sender = connection.sender().clone();
            blocking(move || {
                let mut last = None::<std::time::Instant>;
                import_with(
                    &runtime,
                    &asked.model,
                    &asked.path,
                    &cancel,
                    &mut |done, total| {
                        if done < total && last.is_some_and(|t| t.elapsed().as_millis() < 200) {
                            return;
                        }
                        last = Some(std::time::Instant::now());
                        let _ = sender.push(rpc::notification_line(
                            "ai.import.progress",
                            &json!({"model": asked.model, "done": done, "total": total}),
                        ));
                    },
                )
            })
            .await?
        }
        "ai.remove" => {
            let asked: Named = rpc::params(method, r#"{"model": "migan"}"#, params)?;
            blocking(move || remove(&runtime, &asked.model)).await?
        }
        "ai.verify" => {
            let asked: Named = rpc::params(method, r#"{"model": "migan"}"#, params)?;
            blocking(move || verify(&runtime, &asked.model)).await?
        }
        _ => {
            return Err(Fault::new(
                rpc::METHOD_NOT_FOUND,
                format!("there is no method {method}"),
            )
            .into())
        }
    };
    // Told before it is answered, as every change of the engine is.
    let project = session::snapshot(engine).await;
    engine.video_parts().jobs.filling().models_changed(&project);
    session::tell_everyone(engine, "ai.changed", &json!({})).await;
    Ok(answer(connection, id, &result))
}

/// What `ai.models` answers: the runtime, then each runtime and each model of the registry, in
/// its order, with what it is on this computer.
fn listing(runtime: &Runtime) -> Value {
    let statuses = runtime.statuses();
    let mut runtimes = Vec::new();
    let mut models = Vec::new();
    for (kind, entry) in runtime.registry().entries() {
        let Some(status) = statuses.iter().find(|status| status.id == entry.id) else {
            continue;
        };
        match kind {
            registry::Kind::Runtime => runtimes.push(listed(kind, entry, status)),
            registry::Kind::Model => models.push(listed(kind, entry, status)),
        }
    }
    json!({
        "runtime": runtime_of(&runtime.state(), runtime.memory()),
        "runtimes": runtimes,
        "models": models,
    })
}

/// The runtime as `ai.models` tells it: whether a model can run, on what, what is loaded and
/// installed, why models do not run as wanted, and the memory that they hold.
fn runtime_of(state: &RuntimeState, memory: Memory) -> Value {
    let loaded = state
        .loaded
        .as_ref()
        .map(|loaded| json!({"version": loaded.version, "device": loaded.device}));
    let cpu = state
        .cpu
        .as_ref()
        .map(|cpu| json!({"path": cpu.path.to_string_lossy(), "version": cpu.version}));
    let mut told = json!({
        "available": state.available,
        "device": state.device,
        "wanted": state.wanted,
        "loaded": loaded,
        "cpu": cpu,
        "gpu": {"installed": state.gpu.installed, "version": state.gpu.version},
        "memory": memory,
    });
    if let Some(problem) = &state.problem {
        told["problem"] = json!(problem);
    }
    if let Some(detail) = &state.detail {
        told["detail"] = json!(detail);
    }
    if let Some(adapter) = &state.adapter {
        told["adapter"] = json!(adapter);
    }
    told
}

/// An entry of the registry with what it is on this computer: its fields as the registry holds
/// them, each file with where it is kept (`path`), where it is written while it is downloaded
/// (`part`) and its `state`; the entry's `state` (for the device in force), its state for each
/// device where its files name devices (`by_device`), `licence_missing` where it is told, and of
/// a model whether a session of it is `loaded`.
fn listed(kind: registry::Kind, entry: &Entry, status: &EntryStatus) -> Value {
    let mut written = serde_json::to_value(entry).unwrap_or_default();
    let files: Vec<Value> = entry
        .files
        .iter()
        .map(|file| file_of(file, status))
        .collect();
    written["files"] = Value::Array(files);
    written["state"] = json!(status.state);
    if let Some(by_device) = &status.by_device {
        written["by_device"] = json!(by_device);
    }
    if kind == registry::Kind::Model {
        written["loaded"] = json!(status.loaded);
    }
    if licence_missing(status) {
        written["licence_missing"] = json!(true);
    }
    written
}

/// A file of an entry as the registry holds it, with where it is kept, where it is written while
/// it is downloaded, and what it is on this computer.
fn file_of(file: &File, status: &EntryStatus) -> Value {
    let mut written = serde_json::to_value(file).unwrap_or_default();
    if let Some(found) = status.files.iter().find(|found| found.name == file.name) {
        written["path"] = json!(found.path.to_string_lossy());
        written["part"] = json!(found.part.to_string_lossy());
        written["state"] = json!(found.state);
    }
    written
}

/// Whether an entry is told that one of its licence files is not there: only where its files that
/// run are (installed or imported), so that a model that is not there at all is told missing, and
/// nothing more.
fn licence_missing(status: &EntryStatus) -> bool {
    status.licence_missing && status.state.is_present()
}

/// What `ai.import`, `ai.remove` and `ai.verify` answer: the entry's state, and
/// `licence_missing` where it is told.
fn stood(status: &EntryStatus) -> Value {
    let mut told = json!({"state": status.state});
    if licence_missing(status) {
        told["licence_missing"] = json!(true);
    }
    told
}

/// `ai.configure`: the device wanted, kept in `ai.json` of the folder of AI, and whether it takes
/// the next start of the engine (a library of another device is loaded in it already).
fn configure(runtime: &Runtime, device: Device) -> Result<Value, Fault> {
    let _changing = changing();
    let restart = runtime
        .set_wanted(device)
        .map_err(|error| folder_fault(&error, &runtime.paths().settings()))?;
    Ok(json!({"device": device, "restart": restart}))
}

/// `ai.import`: the file at `path` taken in as the file of the entry `model` of its name (or as
/// the entry's one file that runs), checked against the SHA-256 that the registry pins, or its
/// SHA-256 recorded where none is pinned. The files that go with it (its `with`: external data,
/// kept in the same folder) are taken in first, from beside it, each by its own name. What is
/// not a file of an entry that the registry knows, and a file whose companions are not beside
/// it, are refused before anything is copied.
#[cfg(test)]
fn import(runtime: &Runtime, model: &str, path: &Path) -> Result<Value, Fault> {
    import_with(
        runtime,
        model,
        path,
        &clavilux_infer::Cancel::new(),
        &mut |_, _| {},
    )
}

fn import_with(
    runtime: &Runtime,
    model: &str,
    path: &Path,
    cancel: &clavilux_infer::Cancel,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<Value, Fault> {
    known(runtime, model)?;
    if !path.is_absolute() {
        return Err(
            Fault::params(format!("{} is not an absolute path", path.display()))
                .with_data(json!({"reason": "relative", "path": path.to_string_lossy()})),
        );
    }
    if !path.is_file() {
        return Err(Fault::params(format!("{} is not a file", path.display()))
            .with_data(json!({"reason": "not_a_file", "path": path.to_string_lossy()})));
    }
    let companions = beside(runtime, model, path)?;
    let _changing = changing();
    let size = |file: &Path| file.metadata().map_or(0, |m| m.len());
    let total = companions
        .iter()
        .fold(size(path), |n, p| n.saturating_add(size(p)));
    let mut offset = 0;
    progress(0, total);
    for companion in &companions {
        runtime
            .import_with(model, companion, cancel, &mut |n| {
                progress(offset + n, total);
            })
            .map_err(|error| refused_by(&error, model))?;
        offset += size(companion);
    }
    let status = runtime
        .import_with(model, path, cancel, &mut |n| progress(offset + n, total))
        .map_err(|error| {
            if matches!(error, InferError::Missing(_)) {
                not_its_file(&error, model, path)
            } else {
                refused_by(&error, model)
            }
        })?;
    Ok(stood(&status))
}

/// The files that go with the file of `model` that `path` is taken in as (its `with`), each
/// beside it under its own name; none where `path` is no file of the entry (its import says why).
///
/// # Errors
/// One of them is not beside it (`-32602`, `with_missing`, with the names missing).
fn beside(runtime: &Runtime, model: &str, path: &Path) -> Result<Vec<PathBuf>, Fault> {
    let Ok(file) = runtime.import_target(model, path) else {
        return Ok(Vec::new());
    };
    let folder = path.parent().unwrap_or(path);
    let missing: Vec<&str> = file
        .with
        .iter()
        .map(String::as_str)
        .filter(|name| !folder.join(name).is_file())
        .collect();
    if missing.is_empty() {
        return Ok(file.with.iter().map(|name| folder.join(name)).collect());
    }
    let message = format!(
        "{} goes with {}, and is not beside it",
        missing.join(", "),
        path.display()
    );
    Err(Fault::params(message.clone()).with_data(json!({
        "reason": "with_missing",
        "model": model,
        "path": path.to_string_lossy(),
        "missing": missing,
        "message": message,
    })))
}

/// `ai.remove`: the sessions of `model` let go of, and its files, their parts and its record of
/// imports deleted.
fn remove(runtime: &Runtime, model: &str) -> Result<Value, Fault> {
    known(runtime, model)?;
    let _changing = changing();
    let status = runtime
        .remove(model)
        .map_err(|error| refused_by(&error, model))?;
    Ok(stood(&status))
}

/// `ai.verify`: the files of `model` checked again as they are now, after the main process put a
/// download in place. A file that is not right is left as it is, told `corrupt`, for the desktop
/// to show and remove.
fn verify(runtime: &Runtime, model: &str) -> Result<Value, Fault> {
    known(runtime, model)?;
    let _changing = changing();
    let status = runtime.verify(model).ok_or_else(|| unknown(model))?;
    Ok(stood(&status))
}

/// That the registry knows `model`, a model or a runtime.
fn known(runtime: &Runtime, model: &str) -> Result<(), Fault> {
    if runtime.registry().entry(model).is_some() {
        Ok(())
    } else {
        Err(unknown(model))
    }
}

/// A model that the registry does not know (`-32602`, `missing`).
fn unknown(model: &str) -> Fault {
    Fault::params(format!(
        "there is no model or runtime {model} in the registry"
    ))
    .with_data(json!({"reason": "missing", "what": "model", "model": model}))
}

/// A file named as none of the files of `model`, which has more than one that runs: which of them
/// it is to be cannot be told (`-32602`, `file_name`).
fn not_its_file(error: &InferError, model: &str, path: &Path) -> Fault {
    let message = error.to_string();
    Fault::params(message.clone()).with_data(json!({
        "reason": "file_name",
        "model": model,
        "path": path.to_string_lossy(),
        "message": message,
    }))
}

/// What a change of the files of `model` that `clavilux_infer` refused is answered with.
fn refused_by(error: &InferError, model: &str) -> Fault {
    let message = error.to_string();
    let (code, mut data) = match error {
        // A file of another SHA-256, or of another size, than the registry pins: deleted, and
        // nothing of it kept.
        InferError::Corrupt(_) => (rpc::REFUSED, json!({"reason": "sha256"})),
        // The runtime that this engine loaded: it is changed after the engine restarts.
        InferError::Load(_) => (rpc::REFUSED, json!({"reason": "loaded"})),
        InferError::Missing(_) => (
            rpc::INVALID_PARAMS,
            json!({"reason": "missing", "what": "model"}),
        ),
        InferError::Unpinned(_) => (rpc::REFUSED, json!({"reason": "unpinned"})),
        // A file that could not be read or written, or what no change of files meets.
        _ => (rpc::CANNOT_READ, json!({"reason": "ai_folder"})),
    };
    data["model"] = json!(model);
    data["message"] = json!(message);
    Fault::new(code, message).with_data(data)
}

/// A file of the folder of AI that cannot be read or written (`-32002`, `ai_folder`).
fn folder_fault(error: &InferError, path: &Path) -> Fault {
    let message = format!("{}: {error}", path.display());
    Fault::new(rpc::CANNOT_READ, message.clone()).with_data(json!({
        "reason": "ai_folder",
        "path": path.to_string_lossy(),
        "message": message,
    }))
}

/// `ai.import` names a file of this computer, which the desktop's main process chose in the dialog
/// of the system: a client that is not the desktop is refused (`-32001`, `desktop`), as
/// `window.bind` refuses one.
fn only_the_desktop(kind: Kind, method: &str) -> Result<(), Fault> {
    if kind == Kind::Desktop {
        return Ok(());
    }
    Err(
        Fault::new(rpc::REFUSED, format!("only the desktop calls {method}"))
            .with_data(json!({"reason": "desktop"})),
    )
}

/// The lock of the changes of the folder of AI, taken also where a thread that held it panicked:
/// the files are whole at every step that could.
fn changing() -> MutexGuard<'static, ()> {
    CHANGING.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Run `work` on a thread of its own, where it may read, hash and write files.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    }
}

#[cfg(test)]
mod tests {
    //! The answers of the methods of inference over a runtime of a registry of the tests, whose
    //! folder of AI is a folder of the test (`CLAVILUX_AI_HOME`, as the environment would name
    //! it). None needs a library of ONNX Runtime, and none loads one. They were written without a
    //! build (2026-11-28) and have not run yet; they hold no numeric bound.

    use std::ffi::OsString;
    use std::fmt::Write as _;

    use clavilux_infer::paths::AI_HOME_VARIABLE;
    use clavilux_infer::{Paths, Registry};
    use sha2::{Digest as _, Sha256};

    use super::*;

    /// The bytes of the file that runs of the pinned model: no model, but of a known SHA-256.
    const MODEL: &[u8] = b"the bytes of a fake model";
    /// The bytes of the licence of the pinned model.
    const LICENCE: &[u8] = b"MIT License";
    /// The bytes of the file of the model that pins nothing.
    const LOOSE: &[u8] = b"the bytes of a model that pins nothing";

    fn sha256_of(bytes: &[u8]) -> String {
        let mut hex = String::with_capacity(64);
        for byte in &Sha256::digest(bytes) {
            write!(hex, "{byte:02x}").unwrap();
        }
        hex
    }

    /// A registry of the GPU runtime, which pins nothing; `fake`, a model of one file that runs
    /// and its licence, both pinned; `loose`, one that pins nothing; `pair`, a model of two
    /// files that run; and, as the video models are, `ext`, a model whose file has external data
    /// that goes with it, `split`, a model of a file for each device and a configuration, and
    /// `processor`, a model of the processor alone; none of the last three pins anything.
    fn registry() -> Registry {
        let json = json!({
            "version": 1,
            "mirror": "https://mirror.test/",
            "runtimes": [{
                "id": "onnxruntime-directml", "version": "1.24.4",
                "title": "ONNX Runtime with DirectML", "licence": "MIT",
                "files": [
                    {"name": "onnxruntime.dll", "size": null, "sha256": null,
                     "urls": ["<mirror>onnxruntime.dll"]},
                    {"name": "DirectML.dll", "size": null, "sha256": null,
                     "urls": ["<mirror>DirectML.dll"]},
                    {"name": "LICENSE.txt", "size": null, "sha256": null,
                     "urls": ["<mirror>LICENSE.txt"], "role": "licence"}
                ]
            }],
            "models": [
                {
                    "id": "fake", "version": "2", "title": "Fake", "purpose": ["subject"],
                    "licence": "MIT", "memory": 1000,
                    "files": [
                        {"name": "fake.onnx", "size": MODEL.len(), "sha256": sha256_of(MODEL),
                         "urls": ["<mirror>fake-2-fake.onnx"],
                         "inputs": [{"name": "x", "type": "f32", "shape": [1, 3, -1, -1],
                                     "layout": "nchw", "range": [0, 1]}],
                         "outputs": [{"name": "y", "type": "f32", "shape": [1, 1, -1, -1]}]},
                        {"name": "LICENSE", "size": LICENCE.len(), "sha256": sha256_of(LICENCE),
                         "urls": ["<mirror>fake-2-LICENSE"], "role": "licence"}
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
                },
                {
                    "id": "pair", "version": "1", "title": "Pair", "licence": "MIT",
                    "files": [
                        {"name": "encoder.onnx", "size": null, "sha256": null,
                         "urls": ["<mirror>pair-1-encoder.onnx"]},
                        {"name": "decoder.onnx", "size": null, "sha256": null,
                         "urls": ["<mirror>pair-1-decoder.onnx"]}
                    ]
                },
                {
                    "id": "ext", "version": "1", "title": "External", "licence": "MIT",
                    "files": [
                        {"name": "model.onnx", "size": null, "sha256": null,
                         "urls": ["<mirror>ext-1-model.onnx"], "with": ["model.onnx_data"]},
                        {"name": "model.onnx_data", "size": null, "sha256": null,
                         "urls": ["<mirror>ext-1-model.onnx_data"], "role": "data"}
                    ]
                },
                {
                    "id": "split", "version": "1", "title": "Split", "licence": "MIT",
                    "vram": 2048,
                    "files": [
                        {"name": "encoder_int8.onnx", "size": null, "sha256": null,
                         "urls": ["<mirror>split-1-encoder_int8.onnx"],
                         "graph": "encoder", "device": "cpu"},
                        {"name": "encoder_fp16.onnx", "size": null, "sha256": null,
                         "urls": ["<mirror>split-1-encoder_fp16.onnx"],
                         "graph": "encoder", "device": "gpu"},
                        {"name": "config.json", "size": null, "sha256": null,
                         "urls": ["<mirror>split-1-config.json"], "role": "config"}
                    ]
                },
                {
                    "id": "processor", "version": "1", "title": "Processor", "licence": "MIT",
                    "devices": "cpu",
                    "files": [
                        {"name": "processor.onnx", "size": null, "sha256": null,
                         "urls": ["<mirror>processor-1-processor.onnx"]}
                    ]
                }
            ]
        });
        Registry::parse(&json.to_string()).unwrap()
    }

    /// The runtime of the registry of the tests whose folder of AI is `ai` in `dir`, as
    /// `CLAVILUX_AI_HOME` names it: no library of ONNX Runtime is named, and none is loaded.
    fn runtime_in(dir: &Path) -> Runtime {
        let home: OsString = dir.join("ai").into_os_string();
        let lookup = move |name: &str| (name == AI_HOME_VARIABLE).then(|| home.clone());
        Runtime::with_registry(Paths::from_lookup(&lookup, None), registry())
    }

    /// The folder of AI of `runtime_in`, as the runtime makes it absolute.
    fn root_in(dir: &Path) -> PathBuf {
        std::path::absolute(dir.join("ai")).unwrap()
    }

    /// A file that the user chose in the dialog of the system, named `name`, of `bytes`.
    fn chosen(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
        let folder = dir.join("chosen");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    /// The entry `id` of the list `list` (`runtimes` or `models`) of what `ai.models` answers.
    fn entry_of<'a>(listed: &'a Value, list: &str, id: &str) -> &'a Value {
        listed[list]
            .as_array()
            .unwrap()
            .iter()
            .find(|entry| entry["id"] == id)
            .unwrap()
    }

    fn path_of(value: &Value) -> PathBuf {
        PathBuf::from(value.as_str().unwrap())
    }

    /// The code of a fault and the reason that its data says.
    fn refusal(fault: &Fault) -> (i64, Value) {
        let reason = fault
            .data
            .as_ref()
            .map_or(Value::Null, |data| data["reason"].clone());
        (fault.code, reason)
    }

    #[test]
    fn the_runtimes_and_models_are_listed_with_each_file_where_it_is_kept_under_the_folder_of_ai() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let root = root_in(dir.path());
        let listed = listing(&runtime);

        let told = &listed["runtime"];
        assert_eq!(told["available"], false);
        assert_eq!(told["device"], "cpu");
        assert_eq!(told["wanted"], "cpu");
        assert_eq!(told["loaded"], Value::Null);
        assert_eq!(told["cpu"], Value::Null);
        // The version of the GPU runtime that the registry names; on macOS, where the card runs
        // with the CPU's library, that of this library, which is not there.
        let gpu_version = if cfg!(target_os = "macos") {
            Value::Null
        } else {
            json!("1.24.4")
        };
        assert_eq!(
            told["gpu"],
            json!({"installed": false, "version": gpu_version})
        );
        assert_eq!(told["problem"], "no_runtime");
        assert_eq!(told["memory"]["models"], 0);

        let fake = entry_of(&listed, "models", "fake");
        assert_eq!(fake["title"], "Fake");
        assert_eq!(fake["purpose"], json!(["subject"]));
        assert_eq!(fake["state"], "missing");
        assert_eq!(fake["loaded"], false);
        assert_eq!(fake.get("licence_missing"), None);
        let folder = root.join("models").join("fake").join("2");
        let files = fake["files"].as_array().unwrap();
        assert_eq!(files.len(), 2);
        assert_eq!(files[0]["name"], "fake.onnx");
        assert_eq!(files[0]["sha256"], sha256_of(MODEL));
        assert_eq!(
            files[0]["urls"],
            json!(["https://mirror.test/fake-2-fake.onnx"])
        );
        assert_eq!(files[0]["inputs"][0]["layout"], "nchw");
        assert_eq!(files[0].get("role"), None);
        assert_eq!(files[0]["state"], "missing");
        assert_eq!(path_of(&files[0]["path"]), folder.join("fake.onnx"));
        assert_eq!(path_of(&files[0]["part"]), folder.join("fake.onnx.part"));
        assert_eq!(files[1]["name"], "LICENSE");
        assert_eq!(files[1]["role"], "licence");
        assert_eq!(path_of(&files[1]["path"]), folder.join("LICENSE"));
        // A model that pins nothing cannot be downloaded, only imported.
        assert_eq!(entry_of(&listed, "models", "loose")["state"], "unpinned");

        let gpu = entry_of(&listed, "runtimes", "onnxruntime-directml");
        assert_eq!(gpu["state"], "unpinned");
        assert_eq!(gpu.get("loaded"), None);
        let folder = root
            .join("runtime")
            .join("onnxruntime-directml")
            .join("1.24.4");
        assert_eq!(
            path_of(&gpu["files"][0]["path"]),
            folder.join("onnxruntime.dll")
        );
        assert_eq!(
            path_of(&gpu["files"][1]["part"]),
            folder.join("DirectML.dll.part")
        );
    }

    #[test]
    fn a_file_of_the_sha256_that_the_registry_pins_is_taken_in_and_told_without_its_licence() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let folder = root_in(dir.path()).join("models").join("fake").join("2");
        let model = chosen(dir.path(), "fake.onnx", MODEL);
        assert_eq!(
            import(&runtime, "fake", &model).unwrap(),
            json!({"state": "installed", "licence_missing": true})
        );
        assert_eq!(std::fs::read(folder.join("fake.onnx")).unwrap(), MODEL);
        // The file chosen is copied, not moved, and nothing is left of its part.
        assert_eq!(std::fs::read(&model).unwrap(), MODEL);
        assert!(!folder.join("fake.onnx.part").exists());
        let listed = listing(&runtime);
        let fake = entry_of(&listed, "models", "fake");
        assert_eq!(fake["state"], "installed");
        assert_eq!(fake["licence_missing"], true);
        assert_eq!(fake["files"][0]["state"], "installed");
        assert_eq!(fake["files"][1]["state"], "missing");

        // Its licence taken in after it, nothing is missing any more.
        let licence = chosen(dir.path(), "LICENSE", LICENCE);
        assert_eq!(
            import(&runtime, "fake", &licence).unwrap(),
            json!({"state": "installed"})
        );
        let listed = listing(&runtime);
        let fake = entry_of(&listed, "models", "fake");
        assert_eq!(fake.get("licence_missing"), None);
        assert_eq!(fake["files"][1]["state"], "installed");
    }

    #[test]
    fn a_file_of_another_sha256_than_the_registry_pins_is_refused_and_nothing_of_it_is_kept() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let folder = root_in(dir.path()).join("models").join("fake").join("2");
        let other = chosen(dir.path(), "fake.onnx", b"the bytes of another model");
        let fault = import(&runtime, "fake", &other).unwrap_err();
        assert_eq!(refusal(&fault), (rpc::REFUSED, json!("sha256")));
        assert_eq!(fault.data.as_ref().unwrap()["model"], "fake");
        assert!(!folder.join("fake.onnx").exists());
        assert!(!folder.join("fake.onnx.part").exists());
        let listed = listing(&runtime);
        assert_eq!(entry_of(&listed, "models", "fake")["state"], "missing");
    }

    #[test]
    fn a_file_of_a_model_that_pins_nothing_is_taken_in_with_its_sha256_recorded() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let folder = root_in(dir.path()).join("models").join("loose").join("1");
        // A file of a name of its own is taken as the model's one file that runs.
        let model = chosen(dir.path(), "weights.onnx", LOOSE);
        assert_eq!(
            import(&runtime, "loose", &model).unwrap(),
            json!({"state": "imported", "licence_missing": true})
        );
        assert_eq!(std::fs::read(folder.join("loose.onnx")).unwrap(), LOOSE);
        let record: Value =
            serde_json::from_slice(&std::fs::read(folder.join("imported.json")).unwrap()).unwrap();
        assert_eq!(record, json!({"files": {"loose.onnx": sha256_of(LOOSE)}}));
        let listed = listing(&runtime);
        let loose = entry_of(&listed, "models", "loose");
        assert_eq!(loose["state"], "imported");
        assert_eq!(loose["files"][0]["state"], "imported");
        assert_eq!(loose["licence_missing"], true);
    }

    #[test]
    fn what_is_not_a_file_of_an_entry_that_the_registry_knows_is_refused_before_anything_is_copied()
    {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let model = chosen(dir.path(), "fake.onnx", MODEL);
        let folder = dir.path().join("chosen");
        let gone = folder.join("gone.onnx");
        let refused = |id: &str, path: &Path| refusal(&import(&runtime, id, path).unwrap_err());
        assert_eq!(
            refused("nothing", model.as_path()),
            (rpc::INVALID_PARAMS, json!("missing"))
        );
        assert_eq!(
            refused("fake", Path::new("chosen/fake.onnx")),
            (rpc::INVALID_PARAMS, json!("relative"))
        );
        assert_eq!(
            refused("fake", folder.as_path()),
            (rpc::INVALID_PARAMS, json!("not_a_file"))
        );
        assert_eq!(
            refused("fake", gone.as_path()),
            (rpc::INVALID_PARAMS, json!("not_a_file"))
        );
        // A model of two files that run takes a file only by the name of one of them.
        let other = chosen(dir.path(), "other.onnx", LOOSE);
        assert_eq!(
            refused("pair", other.as_path()),
            (rpc::INVALID_PARAMS, json!("file_name"))
        );
        assert!(!root_in(dir.path()).join("models").exists());
    }

    #[test]
    fn a_model_removed_has_its_files_their_parts_and_its_record_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let folder = root_in(dir.path()).join("models").join("loose").join("1");
        import(&runtime, "loose", &chosen(dir.path(), "loose.onnx", LOOSE)).unwrap();
        // The part of a download of its licence that was let go.
        std::fs::write(folder.join("LICENSE.part"), b"MI").unwrap();
        assert_eq!(
            remove(&runtime, "loose").unwrap(),
            json!({"state": "unpinned"})
        );
        assert!(!folder.join("loose.onnx").exists());
        assert!(!folder.join("LICENSE.part").exists());
        assert!(!folder.join("imported.json").exists());
        assert!(!folder.exists());
        let listed = listing(&runtime);
        assert_eq!(entry_of(&listed, "models", "loose")["state"], "unpinned");

        // A pinned model removed is missing again.
        import(&runtime, "fake", &chosen(dir.path(), "fake.onnx", MODEL)).unwrap();
        assert_eq!(
            remove(&runtime, "fake").unwrap(),
            json!({"state": "missing"})
        );
        let folder = root_in(dir.path()).join("models").join("fake").join("2");
        assert!(!folder.join("fake.onnx").exists());
        let unknown = remove(&runtime, "nothing").unwrap_err();
        assert_eq!(refusal(&unknown), (rpc::INVALID_PARAMS, json!("missing")));
    }

    #[test]
    fn a_download_that_runs_is_told_partial_and_one_put_in_place_is_verified() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let folder = root_in(dir.path()).join("models").join("fake").join("2");
        std::fs::create_dir_all(&folder).unwrap();
        std::fs::write(folder.join("fake.onnx.part"), &MODEL[..4]).unwrap();
        let listed = listing(&runtime);
        let fake = entry_of(&listed, "models", "fake");
        assert_eq!(fake["state"], "partial");
        assert_eq!(fake["files"][0]["state"], "partial");

        // The main process renames each part once it is whole and checked, then asks.
        std::fs::remove_file(folder.join("fake.onnx.part")).unwrap();
        std::fs::write(folder.join("fake.onnx"), MODEL).unwrap();
        std::fs::write(folder.join("LICENSE"), LICENCE).unwrap();
        assert_eq!(
            verify(&runtime, "fake").unwrap(),
            json!({"state": "installed"})
        );
        // A file put in place that is not the one pinned is told, and left for the desktop to
        // show and remove.
        std::fs::write(folder.join("fake.onnx"), b"a model of other bytes and size").unwrap();
        assert_eq!(
            verify(&runtime, "fake").unwrap(),
            json!({"state": "corrupt"})
        );
        assert!(folder.join("fake.onnx").exists());
        let unknown = verify(&runtime, "nothing").unwrap_err();
        assert_eq!(refusal(&unknown), (rpc::INVALID_PARAMS, json!("missing")));
    }

    #[test]
    fn the_device_wanted_is_kept_and_takes_no_restart_where_no_runtime_is_loaded() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let root = root_in(dir.path());
        // The tests load no library of ONNX Runtime: a device chosen is taken at once.
        assert_eq!(listing(&runtime)["runtime"]["loaded"], Value::Null);
        assert_eq!(
            configure(&runtime, Device::Gpu).unwrap(),
            json!({"device": "gpu", "restart": false})
        );
        let kept: Value =
            serde_json::from_slice(&std::fs::read(root.join("ai.json")).unwrap()).unwrap();
        assert_eq!(kept, json!({"device": "gpu"}));
        assert_eq!(listing(&runtime)["runtime"]["wanted"], "gpu");
        // An engine started again wants what was kept.
        assert_eq!(runtime_in(dir.path()).wanted(), Device::Gpu);
        assert_eq!(
            configure(&runtime, Device::Cpu).unwrap(),
            json!({"device": "cpu", "restart": false})
        );
        assert_eq!(runtime_in(dir.path()).wanted(), Device::Cpu);
    }

    #[test]
    fn only_the_desktop_takes_in_a_file_and_the_methods_are_the_five_of_the_protocol() {
        assert_eq!(only_the_desktop(Kind::Desktop, "ai.import"), Ok(()));
        for kind in [Kind::Agent, Kind::Cli] {
            let fault = only_the_desktop(kind, "ai.import").unwrap_err();
            assert_eq!(refusal(&fault), (rpc::REFUSED, json!("desktop")));
        }
        for method in [
            "ai.models",
            "ai.configure",
            "ai.import",
            "ai.remove",
            "ai.verify",
        ] {
            assert!(is_method(method), "{method}");
        }
        for method in ["ai.changed", "ai", "ai.models.list", "photo.job"] {
            assert!(!is_method(method), "{method}");
        }
    }

    #[test]
    fn the_params_of_a_change_are_read_strictly() {
        let raw = |text: &str| RawValue::from_string(text.to_owned()).unwrap();
        let gpu = raw(r#"{"device": "gpu"}"#);
        let asked: Configure = rpc::params("ai.configure", "{device}", Some(&gpu)).unwrap();
        assert_eq!(asked.device, Device::Gpu);
        for wrong in [r#"{"device": "tpu"}"#, r#"{"device": "gpu", "x": 1}"#, "{}"] {
            let wrong = raw(wrong);
            assert!(rpc::params::<Configure>("ai.configure", "{device}", Some(&wrong)).is_err());
        }
        let import = raw(r#"{"model": "migan", "path": "C:/a.onnx", "x": 1}"#);
        assert!(rpc::params::<Import>("ai.import", "{model, path}", Some(&import)).is_err());
        let named = raw(r#"{"model": "migan"}"#);
        let asked: Named = rpc::params("ai.remove", "{model}", Some(&named)).unwrap();
        assert_eq!(asked.model, "migan");
    }

    #[test]
    fn a_file_without_its_external_data_beside_it_is_refused_and_with_it_both_are_taken_in() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let folder = root_in(dir.path()).join("models").join("ext").join("1");
        let model = chosen(dir.path(), "model.onnx", MODEL);
        let fault = import(&runtime, "ext", &model).unwrap_err();
        assert_eq!(
            refusal(&fault),
            (rpc::INVALID_PARAMS, json!("with_missing"))
        );
        assert_eq!(
            fault.data.as_ref().unwrap()["missing"],
            json!(["model.onnx_data"])
        );
        assert!(!root_in(dir.path()).join("models").exists());

        // Its external data put beside it, both are taken in, each recorded by its SHA-256.
        chosen(dir.path(), "model.onnx_data", LOOSE);
        assert_eq!(
            import(&runtime, "ext", &model).unwrap(),
            json!({"state": "imported"})
        );
        assert_eq!(std::fs::read(folder.join("model.onnx")).unwrap(), MODEL);
        assert_eq!(
            std::fs::read(folder.join("model.onnx_data")).unwrap(),
            LOOSE
        );
        let record: Value =
            serde_json::from_slice(&std::fs::read(folder.join("imported.json")).unwrap()).unwrap();
        let expected = json!({"files": {
            "model.onnx": sha256_of(MODEL),
            "model.onnx_data": sha256_of(LOOSE),
        }});
        assert_eq!(record, expected);
        let listed = listing(&runtime);
        let ext = entry_of(&listed, "models", "ext");
        assert_eq!(ext["state"], "imported");
        assert_eq!(ext["files"][0]["with"], json!(["model.onnx_data"]));
        assert_eq!(ext["files"][1]["role"], "data");
    }

    #[test]
    fn an_entry_whose_files_name_devices_is_told_for_each_device_with_its_fields_as_written() {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let listed = listing(&runtime);
        let split = entry_of(&listed, "models", "split");
        assert_eq!(split["vram"], 2048);
        assert_eq!(split.get("devices"), None);
        assert_eq!(split["files"][0]["graph"], "encoder");
        assert_eq!(split["files"][0]["device"], "cpu");
        assert_eq!(split["files"][1]["device"], "gpu");
        assert_eq!(split["files"][2]["role"], "config");
        assert_eq!(
            split["by_device"],
            json!({"cpu": "unpinned", "gpu": "unpinned"})
        );
        let processor = entry_of(&listed, "models", "processor");
        assert_eq!(processor["devices"], "cpu");
        assert_eq!(processor.get("by_device"), None);
        assert_eq!(entry_of(&listed, "models", "fake").get("by_device"), None);
        assert_eq!(listed["runtime"]["memory"]["gpu_models"], 0);

        // Its files for the processor taken in: it is there for the processor, the device in
        // force, and not for the card, whose file it lacks.
        import(
            &runtime,
            "split",
            &chosen(dir.path(), "encoder_int8.onnx", MODEL),
        )
        .unwrap();
        import(
            &runtime,
            "split",
            &chosen(dir.path(), "config.json", LICENCE),
        )
        .unwrap();
        let listed = listing(&runtime);
        let split = entry_of(&listed, "models", "split");
        assert_eq!(split["state"], "imported");
        assert_eq!(
            split["by_device"],
            json!({"cpu": "imported", "gpu": "unpinned"})
        );
    }

    #[test]
    fn the_runtime_tells_its_graphics_card_the_memory_of_the_models_on_it_and_a_card_that_is_full()
    {
        let dir = tempfile::tempdir().unwrap();
        let runtime = runtime_in(dir.path());
        let state = RuntimeState {
            problem: Some("vram".to_owned()),
            detail: Some(
                "the graphics card's memory is full: split runs on the processor".to_owned(),
            ),
            adapter: Some("A graphics card".to_owned()),
            ..runtime.state()
        };
        let memory = Memory {
            models: 3 << 20,
            gpu_models: 2 << 20,
            card: None,
        };
        let told = runtime_of(&state, memory);
        assert_eq!(told["adapter"], "A graphics card");
        assert_eq!(told["problem"], "vram");
        assert_eq!(
            told["memory"],
            json!({"models": 3 << 20, "gpu_models": 2 << 20})
        );
        let unnamed = RuntimeState {
            adapter: None,
            ..runtime.state()
        };
        assert_eq!(runtime_of(&unnamed, memory).get("adapter"), None);
    }
}

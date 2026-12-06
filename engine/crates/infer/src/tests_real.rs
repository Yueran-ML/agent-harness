//! The models of the registry tried with their real files: one ignored test, run by hand once the
//! files of a group are downloaded (its reason says how). For every model whose files are all
//! given, each file is checked by its size and SHA-256 against the registry, taken in where the
//! engine keeps it (`<ai>/models/<id>/<version>/<name>`, then `Runtime::status`), each of its
//! graphs for the processor loaded by the engine's own runtime (`Runtime::session`, the path that
//! the application takes) and held to the contract of the registry (the names, the types and the
//! ranks of its inputs and outputs, and their fixed dimensions), then run once (`Runtime::run`) on
//! inputs of the contract's shapes and ranges; its outputs are held to the contract's shapes and
//! ranges, every float finite. It says every model that it checked and every one that it passed
//! over, and why.
//!
//! Written without a build (2026-12-04): none of it has run yet.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the samples made for a run are spread over the small ranges of the contracts, and \
              the samples given back are compared as f64"
)]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::PoisonError;

use ort::value::{Outlet, TensorElementType};

use crate::paths::{Paths, ORT_VARIABLE};
use crate::registry::{Element, Entry, File, Kind, Layout, Registry, TensorSpec};
use crate::runtime::{Device, Runtime};
use crate::session::{sha256_file, Cancel, State};
use crate::tensor::{Input, Output, OutputData};

// ---------------------------------------------------------------------------------------------
// The bounds of this file. Those marked GUESS were written without the test having run.
// ---------------------------------------------------------------------------------------------

/// How far beyond the range of its contract a float that a model gives may lie: what the
/// rounding of a sigmoid or of a sum may add. GUESS.
const SLACK: f64 = 1e-3;

/// The variable of the environment that names the folder of the models' files.
const MODELS_VARIABLE: &str = "COLUMBINA_REAL_MODELS";

/// The rows and the columns that a picture of a dynamic size is given: a photo of 3:2, each a
/// multiple of 32 (as `MODNet` needs).
const HEIGHT: usize = 512;
const WIDTH: usize = 768;

/// What another dynamic dimension is given, by the name that the contract gives it.
const SIZES: [(&str, usize); 4] = [
    ("height", HEIGHT),
    ("width", WIDTH),
    ("points", 2),
    ("batch", 1),
];

/// What a dynamic dimension that the contract does not name is given (the points of a prompt).
const OTHER: usize = 2;

/// What the test found, in words.
#[derive(Debug, Default)]
struct Report {
    /// The models whose files were all given, each passed or failed, with what each graph gave.
    checked: Vec<String>,
    /// The models that it passed over, and why.
    passed_over: Vec<String>,
    /// What it saw and did not refuse (outputs beyond a contract, files for the card).
    notes: Vec<String>,
    /// What does not hold.
    failures: Vec<String>,
}

#[test]
#[ignore = "needs COLUMBINA_ORT, the folder of onnxruntime.dll (libonnxruntime.dylib on macOS; \
            ONNX Runtime 1.24 or later, for the processor), and COLUMBINA_REAL_MODELS, a folder \
            of the models' files, each named as the mirror names it (<id>-<version>-<name>, as \
            the release ai-models-1 holds them) or put in a folder of its model's id; run alone, \
            with --nocapture"]
fn every_model_whose_real_files_are_given_is_pinned_to_them_loads_and_runs_as_its_contract_says() {
    let Some(folder) = std::env::var_os(MODELS_VARIABLE).filter(|value| !value.is_empty()) else {
        panic!("{MODELS_VARIABLE} names no folder of the models' files");
    };
    let folder = PathBuf::from(folder);
    assert!(folder.is_dir(), "{} is not a folder", folder.display());
    let cpu = Paths::from_env().cpu_library().map(Path::to_owned);
    assert!(
        cpu.as_deref().is_some_and(Path::is_file),
        "{ORT_VARIABLE} names no library of ONNX Runtime: {cpu:?}"
    );
    let dir = tempfile::tempdir().unwrap();
    let runtime = Runtime::new(Paths::new(dir.path().join("ai"), cpu));
    let mut report = Report::default();
    for entry in &Registry::builtin().models {
        match given_files(&folder, entry) {
            Ok(given) => check_model(&runtime, entry, &given, &mut report),
            Err(why) => report.passed_over.push(format!("{}: {why}", entry.id)),
        }
    }
    let loaded = format!("{:?}", runtime.state().loaded);
    let told = told(&report, &loaded);
    println!("{told}");
    assert_ne!(
        report.checked,
        [] as [String; 0],
        "no model has all its files given\n{told}"
    );
    assert_eq!(report.failures, [] as [String; 0], "\n{told}");
}

/// The files of `entry` among those given in `folder`, each with where it is; why not, where one
/// of them is not given or the registry does not pin them.
fn given_files<'a>(folder: &Path, entry: &'a Entry) -> Result<Vec<(&'a File, PathBuf)>, String> {
    let mut given = Vec::new();
    let mut missing = Vec::new();
    for file in &entry.files {
        if let Some(path) = given_file(folder, entry, &file.name) {
            given.push((file, path));
        } else {
            missing.push(file.name.as_str());
        }
    }
    if given.is_empty() {
        return Err("none of its files is given".to_owned());
    }
    if !missing.is_empty() {
        return Err(format!("not given: {}", missing.join(", ")));
    }
    if !entry.pinned() {
        return Err(
            "its files are given, but the registry pins nothing to check them by".to_owned(),
        );
    }
    Ok(given)
}

/// Where the file `name` of `entry` is in `folder`: named as the mirror names it
/// (`<id>-<version>-<name>`), else in a folder of the entry's id.
fn given_file(folder: &Path, entry: &Entry, name: &str) -> Option<PathBuf> {
    [
        folder.join(format!("{}-{}-{name}", entry.id, entry.version)),
        folder.join(&entry.id).join(name),
    ]
    .into_iter()
    .find(|path| path.is_file())
}

/// Check the model `entry` of its files `given`: each taken in and checked, the entry installed
/// as the engine sees it, then each graph for the processor loaded, held to its contract and run
/// once, a graph given what the graphs before it gave by the names of its inputs (the decoder of
/// `EfficientSAM` the embeddings of its encoder).
fn check_model(runtime: &Runtime, entry: &Entry, given: &[(&File, PathBuf)], report: &mut Report) {
    let before = report.failures.len();
    for (file, source) in given {
        if let Err(why) = taken_in(runtime, entry, file, source) {
            report
                .failures
                .push(format!("{}/{}: {why}", entry.id, file.name));
        }
    }
    let status = runtime.status(&entry.id);
    let installed = status
        .as_ref()
        .is_some_and(|status| status.state == State::Installed && !status.licence_missing);
    if !installed {
        report.failures.push(format!(
            "{}: the engine does not find it installed with its licence texts: {status:?}",
            entry.id
        ));
    }
    if report.failures.len() > before {
        report.checked.push(format!(
            "{} (failed): its files are not those pinned",
            entry.id
        ));
        return;
    }
    if !entry.devices.allows(Device::Cpu) {
        report.passed_over.push(format!(
            "{}: its files are those pinned, but it runs on the graphics card alone",
            entry.id
        ));
        return;
    }
    let mut earlier: BTreeMap<String, Output> = BTreeMap::new();
    let mut ran = Vec::new();
    for file in entry.running_files() {
        let what = format!("{}/{}", entry.id, file.name);
        if file.device == Some(Device::Gpu) {
            report.notes.push(format!(
                "{what}: for the graphics card, checked by its SHA-256 alone"
            ));
            continue;
        }
        if let Err(why) = hold_session(runtime, entry, file, &what, report) {
            report.failures.push(format!("{what}: {why}"));
            continue;
        }
        if file.cache.is_some() {
            report.notes.push(format!(
                "{what}: a decoder run step by step, loaded alone (its cache is not in its contract)"
            ));
            continue;
        }
        match run_once(runtime, entry, file, &earlier) {
            Ok(outputs) => {
                hold_outputs(&what, &outputs, &file.outputs, report);
                ran.push(format!("{} gave {}", file.name, described(&outputs)));
                for output in outputs {
                    earlier.insert(output.name.clone(), output);
                }
            }
            Err(why) => report.failures.push(format!("{what}: {why}")),
        }
    }
    runtime.unload(Some(entry.id.as_str()));
    let verdict = if report.failures.len() > before {
        "failed"
    } else {
        "passed"
    };
    report
        .checked
        .push(format!("{} ({verdict}): {}", entry.id, ran.join("; ")));
}

/// Copy the file `source` where the engine keeps the file `file` of `entry`, and check it by its
/// size and its SHA-256 against what the registry pins.
fn taken_in(runtime: &Runtime, entry: &Entry, file: &File, source: &Path) -> Result<(), String> {
    let target = runtime.paths().file(Kind::Model, entry, &file.name);
    if let Some(folder) = target.parent() {
        std::fs::create_dir_all(folder).map_err(|error| error.to_string())?;
    }
    std::fs::copy(source, &target)
        .map_err(|error| format!("{} could not be copied: {error}", source.display()))?;
    let size = std::fs::metadata(&target)
        .map_err(|error| error.to_string())?
        .len();
    if file.size != Some(size) {
        return Err(format!(
            "it is of {size} bytes, and the registry pins {:?}",
            file.size
        ));
    }
    let sha256 = sha256_file(&target).map_err(|error| error.to_string())?;
    if file.sha256.as_deref() != Some(sha256.as_str()) {
        return Err(format!(
            "its SHA-256 is {sha256}, and the registry pins {:?}",
            file.sha256
        ));
    }
    Ok(())
}

/// Load the session of `file` of `entry` as the application does, and hold its inputs and
/// outputs to the contract (not those of a decoder run step by step, whose cache the contract
/// leaves out). The session is let go of before it is run.
fn hold_session(
    runtime: &Runtime,
    entry: &Entry,
    file: &File,
    what: &str,
    report: &mut Report,
) -> Result<(), String> {
    let shared = runtime
        .session(&entry.id, &file.name)
        .map_err(|error| format!("the engine could not load it: {error}"))?;
    let session = shared.lock().unwrap_or_else(PoisonError::into_inner);
    if file.cache.is_none() {
        held_to(what, "input", session.inputs(), &file.inputs, false, report);
        held_to(
            what,
            "output",
            session.outputs(),
            &file.outputs,
            true,
            report,
        );
    }
    Ok(())
}

/// Hold the inputs or the outputs (`side`) that a session gives, `outlets`, to those of the
/// contract, `specs`, in their order: as many (or more, where `more_allowed`: outputs beyond the
/// contract, which the engine gives last), each of the contract's name, type and rank, and of
/// its fixed dimensions where the file fixes them too.
fn held_to(
    what: &str,
    side: &str,
    outlets: &[Outlet],
    specs: &[TensorSpec],
    more_allowed: bool,
    report: &mut Report,
) {
    let counted = if more_allowed {
        outlets.len() >= specs.len()
    } else {
        outlets.len() == specs.len()
    };
    if !counted {
        report.failures.push(format!(
            "{what}: the file has {} {side}s, and the contract {}",
            outlets.len(),
            specs.len()
        ));
    }
    for (outlet, spec) in outlets.iter().zip(specs) {
        let shape: Vec<i64> = outlet
            .dtype()
            .tensor_shape()
            .map_or_else(Vec::new, |shape| shape.iter().copied().collect());
        let element = outlet.dtype().tensor_type().and_then(element_of);
        let mut differs = Vec::new();
        if outlet.name() != spec.name {
            differs.push(format!("is named {}", outlet.name()));
        }
        if element != Some(spec.element) {
            differs.push(format!("is of {:?}", outlet.dtype()));
        }
        if !dimensions_agree(&shape, &spec.shape) {
            differs.push(format!("is of the dimensions {shape:?}"));
        }
        if !differs.is_empty() {
            report.failures.push(format!(
                "{what}: the {side} {} of the contract ({:?} of {:?}) {}",
                spec.name,
                spec.element,
                spec.shape,
                differs.join(", ")
            ));
        }
    }
    for outlet in outlets.iter().skip(specs.len()) {
        report.notes.push(format!(
            "{what}: the file gives the {side} {} beyond its contract, which the engine gives last",
            outlet.name()
        ));
    }
}

/// Whether the dimensions `found` are of the rank of the contract's, `contract`, and each that
/// both fix is the same (-1 is dynamic).
fn dimensions_agree(found: &[i64], contract: &[i64]) -> bool {
    found.len() == contract.len()
        && found
            .iter()
            .zip(contract)
            .all(|(&given, &fixed)| given < 0 || fixed < 0 || given == fixed)
}

/// The type of the registry that a type of ONNX Runtime is, where it is one.
fn element_of(found: TensorElementType) -> Option<Element> {
    match found {
        TensorElementType::Float32 => Some(Element::F32),
        TensorElementType::Uint8 => Some(Element::U8),
        TensorElementType::Int64 => Some(Element::I64),
        TensorElementType::Int32 => Some(Element::I32),
        TensorElementType::Bool => Some(Element::Bool),
        _ => None,
    }
}

/// Run `file` of `entry` once through the engine's runtime, on inputs made for its contract.
fn run_once(
    runtime: &Runtime,
    entry: &Entry,
    file: &File,
    earlier: &BTreeMap<String, Output>,
) -> Result<Vec<Output>, String> {
    let inputs = file
        .inputs
        .iter()
        .map(|spec| input_of(&entry.id, spec, earlier))
        .collect::<Result<Vec<Input>, String>>()?;
    runtime
        .run(&entry.id, &file.name, inputs, &Cancel::new())
        .map_err(|error| format!("the run failed: {error}"))
}

/// The input of the contract `spec` of a graph of `model`: one that its meaning asks for
/// ([`meant_input`]), else what a graph before it gave of its name, else one of its shape (each
/// dynamic dimension made [`concrete`]) whose samples are spread over its range.
fn input_of(
    model: &str,
    spec: &TensorSpec,
    earlier: &BTreeMap<String, Output>,
) -> Result<Input, String> {
    if let Some(input) = meant_input(model, &spec.name) {
        return Ok(input);
    }
    if let Some(output) = earlier.get(&spec.name) {
        return as_input(output);
    }
    let shape = concrete(spec);
    let count: usize = shape.iter().product();
    let [low, high] = spec.range.unwrap_or_else(|| default_range(spec.element));
    let value = |at: usize| low + (high - low) * spread(at);
    let input = match spec.element {
        Element::F32 => {
            let data = (0..count).map(|at| value(at) as f32).collect();
            Input::F32 { shape, data }
        }
        Element::U8 => {
            let data = (0..count).map(|at| value(at).round() as u8).collect();
            Input::U8 { shape, data }
        }
        Element::I64 => {
            let data = (0..count).map(|at| value(at).round() as i64).collect();
            Input::I64 { shape, data }
        }
        Element::I32 => {
            let data = (0..count).map(|at| value(at).round() as i32).collect();
            Input::I32 { shape, data }
        }
        Element::Bool => {
            let data = vec![false; count];
            Input::Bool { shape, data }
        }
    };
    Ok(input)
}

/// The inputs whose values mean something that samples spread over a range would not: the hole
/// of MI-GAN (255 known, 0 the hole, nothing between), the points of `EfficientSAM` in the
/// picture's pixels with their labels and the picture's size, and the state of Silero VAD before
/// its first block (zeros) and its rate.
fn meant_input(model: &str, name: &str) -> Option<Input> {
    let input = match (model, name) {
        ("migan", "mask") => hole(),
        ("efficientsam_ti", "batched_point_coords") => Input::F32 {
            shape: vec![1, 1, 2, 2],
            data: vec![384.0, 256.0, 200.0, 150.0],
        },
        ("efficientsam_ti", "batched_point_labels") => Input::F32 {
            shape: vec![1, 1, 2],
            data: vec![crate::models::efficientsam::POINT; 2],
        },
        // [HEIGHT, WIDTH].
        ("efficientsam_ti", "orig_im_size") => Input::I64 {
            shape: vec![2],
            data: vec![512, 768],
        },
        ("silero_vad", "state") => Input::F32 {
            shape: vec![2, 1, 128],
            data: vec![0.0; 2 * 128],
        },
        ("silero_vad", "sr") => Input::I64 {
            shape: Vec::new(),
            data: vec![i64::from(crate::models::speech::silero::RATE)],
        },
        _ => return None,
    };
    Some(input)
}

/// The mask of MI-GAN of a picture of [`HEIGHT`] × [`WIDTH`]: known (255) but for a hole (0) of
/// half its sides in its middle.
fn hole() -> Input {
    let mut data = vec![255_u8; HEIGHT * WIDTH];
    for row in HEIGHT / 4..HEIGHT * 3 / 4 {
        data[row * WIDTH + WIDTH / 4..row * WIDTH + WIDTH * 3 / 4].fill(0);
    }
    Input::U8 {
        shape: vec![1, 1, HEIGHT, WIDTH],
        data,
    }
}

/// An output of a graph as the input of a later one.
fn as_input(output: &Output) -> Result<Input, String> {
    let shape = output.dims().map_err(|error| error.to_string())?;
    let input = match &output.data {
        OutputData::F32(data) => Input::F32 {
            shape,
            data: data.clone(),
        },
        OutputData::U8(data) => Input::U8 {
            shape,
            data: data.clone(),
        },
        OutputData::I64(data) => Input::I64 {
            shape,
            data: data.clone(),
        },
        OutputData::I32(data) => Input::I32 {
            shape,
            data: data.clone(),
        },
        OutputData::Bool(data) => Input::Bool {
            shape,
            data: data.clone(),
        },
    };
    Ok(input)
}

/// The dimensions of `spec`, each dynamic one made concrete: the rows and the columns of a
/// picture (by its layout) [`HEIGHT`] and [`WIDTH`], another by its name ([`SIZES`]), else
/// [`OTHER`].
fn concrete(spec: &TensorSpec) -> Vec<usize> {
    let picture = spec.layout.map(|layout| match layout {
        Layout::Nchw => (2, 3),
        Layout::Nhwc => (1, 2),
    });
    spec.shape
        .iter()
        .enumerate()
        .map(|(at, &size)| usize::try_from(size).unwrap_or_else(|_| dynamic(spec, at, picture)))
        .collect()
}

/// What the dynamic dimension `at` of `spec` is given, the dimensions of a picture's rows and
/// columns being `picture`.
fn dynamic(spec: &TensorSpec, at: usize, picture: Option<(usize, usize)>) -> usize {
    if let Some((row, column)) = picture {
        if at == row {
            return HEIGHT;
        }
        if at == column {
            return WIDTH;
        }
    }
    let name = spec.dims.get(at).map_or("", String::as_str);
    SIZES
        .iter()
        .find(|(named, _)| *named == name)
        .map_or(OTHER, |&(_, size)| size)
}

/// The range that samples of `element` are spread over where the contract gives none.
fn default_range(element: Element) -> [f64; 2] {
    match element {
        Element::U8 => [0.0, 255.0],
        Element::F32 | Element::I64 | Element::I32 | Element::Bool => [0.0, 1.0],
    }
}

/// A share of 0..=1 for the sample `at`, spread so that neighbours differ.
fn spread(at: usize) -> f64 {
    ((at * 7919) % 1009) as f64 / 1008.0
}

/// Hold the outputs of a run to those of the contract, in their order: each of the contract's
/// name, type and rank, of its fixed dimensions, and of finite samples within its range.
fn hold_outputs(what: &str, outputs: &[Output], specs: &[TensorSpec], report: &mut Report) {
    if outputs.len() < specs.len() {
        report.failures.push(format!(
            "{what}: the run gave {} outputs, and the contract has {}",
            outputs.len(),
            specs.len()
        ));
    }
    for (output, spec) in outputs.iter().zip(specs) {
        let mut differs = Vec::new();
        if output.name != spec.name {
            differs.push(format!("came as {}", output.name));
        }
        let element = element_of_data(&output.data);
        if element != spec.element {
            differs.push(format!("is of {element:?}"));
        }
        if !dimensions_agree(&output.shape, &spec.shape)
            || output.shape.iter().any(|&size| size < 0)
        {
            differs.push(format!("is of the dimensions {:?}", output.shape));
        }
        if let Some(why) = out_of_range(&output.data, spec.range) {
            differs.push(why);
        }
        if !differs.is_empty() {
            report.failures.push(format!(
                "{what}: the output {} of the contract ({:?} of {:?}) {}",
                spec.name,
                spec.element,
                spec.shape,
                differs.join(", ")
            ));
        }
    }
}

/// The type of the samples of an output.
fn element_of_data(data: &OutputData) -> Element {
    match data {
        OutputData::F32(_) => Element::F32,
        OutputData::U8(_) => Element::U8,
        OutputData::I64(_) => Element::I64,
        OutputData::I32(_) => Element::I32,
        OutputData::Bool(_) => Element::Bool,
    }
}

/// The samples of an output as floats; none of booleans.
fn as_floats(data: &OutputData) -> Option<Vec<f64>> {
    let floats = match data {
        OutputData::F32(values) => values.iter().map(|&value| f64::from(value)).collect(),
        OutputData::U8(values) => values.iter().map(|&value| f64::from(value)).collect(),
        OutputData::I64(values) => values.iter().map(|&value| value as f64).collect(),
        OutputData::I32(values) => values.iter().map(|&value| f64::from(value)).collect(),
        OutputData::Bool(_) => return None,
    };
    Some(floats)
}

/// The least and the most of `values` (none of no values).
fn span(values: &[f64]) -> Option<(f64, f64)> {
    let first = *values.first()?;
    Some(values.iter().fold((first, first), |(least, most), &value| {
        (least.min(value), most.max(value))
    }))
}

/// Why the samples of an output do not hold: one that is not finite, or one beyond `range` (and
/// [`SLACK`]).
fn out_of_range(data: &OutputData, range: Option<[f64; 2]>) -> Option<String> {
    let values = as_floats(data)?;
    if let Some(at) = values.iter().position(|value| !value.is_finite()) {
        return Some(format!("its sample {at} is {}", values[at]));
    }
    let [low, high] = range?;
    let (least, most) = span(&values)?;
    (least < low - SLACK || most > high + SLACK)
        .then(|| format!("its samples run from {least} to {most}, beyond {low} to {high}"))
}

/// The outputs of a run in words: each one's name, dimensions and least and most sample.
fn described(outputs: &[Output]) -> String {
    outputs
        .iter()
        .map(|output| {
            let values = as_floats(&output.data).unwrap_or_default();
            let span = span(&values).map_or_else(
                || "of no samples to compare".to_owned(),
                |(least, most)| format!("{least:.4} to {most:.4}"),
            );
            format!("{} {:?} {span}", output.name, output.shape)
        })
        .collect::<Vec<String>>()
        .join(", ")
}

/// What the test found, in lines: the library loaded, the models checked, those passed over, the
/// notes and what does not hold.
fn told(report: &Report, loaded: &str) -> String {
    let mut lines = vec![format!(
        "The models of the registry with their real files ({loaded})."
    )];
    let parts = [
        ("Checked", &report.checked),
        ("Passed over", &report.passed_over),
        ("Notes", &report.notes),
        ("Does not hold", &report.failures),
    ];
    for (title, said) in parts {
        lines.push(format!("{title} ({}):", said.len()));
        lines.extend(said.iter().map(|line| format!("  {line}")));
    }
    lines.join("\n")
}

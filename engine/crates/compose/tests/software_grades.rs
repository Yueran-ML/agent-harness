//! How many correctors a program of colour holds on the software adapter (WARP on Windows) before
//! the picture comes out wrong or the process ends: the compiler of WARP writes beyond its memory
//! at a long shader, of FXC's or of DXC's, optimized or not. Each case is drawn in a process of
//! its own, this test's executable run again, so that a case that ends its process is seen as one
//! by the measurement, which goes on.
//!
//! A case is a kind of program, a number `n` of correctors one after another, with a Magic Mask
//! on each or none, and a compiler of the shaders:
//!
//! - `layer`: a colour graded (`layer.wgsl`, as titles and colours are);
//! - `yuv`: a picture of 4:2:0 graded (`yuv.wgsl`, as footage and photos are), whose colour is
//!   done at two places of the shader;
//! - `stage`: the timeline grade over the canvas (`stage.wgsl`).
//!
//! Each corrector raises red by a hundredth; each Magic Mask is given a whole matte, so that its
//! node corrects everywhere, as one without it does. A case is **right** where every pixel is
//! within [`CLOSE`] of what the processor makes of what is graded (the colour, or the picture as
//! the same adapter draws it without a grade), and opaque, and the card told no error; **wrong**
//! where a pixel is farther (black, or another colour, as WARP draws a shader that it compiled
//! wrongly), or the card told an error; **ended** where the process ended without saying how the
//! case came out (an access violation or a heap corrupted in `d3d10warp.dll`), and **hung** where
//! it said nothing within [`TIMEOUT`], when it is stopped. With the compositor's refusal of a long
//! grade on the software adapter, a case above its bound is **refused**, unless the measurement is
//! told to draw it anyway, which it is.
//!
//! Ignored: a measurement, run by hand in release (as the engine is built: a build with debug
//! assertions has wgpu ask the compilers for code that is not optimized), under the lock of the
//! card:
//!
//! ```text
//! cargo test --release --package columbina-compose --test software_grades -- --ignored --exact
//!     the_correctors_that_the_software_adapter_holds_are_measured --nocapture --test-threads=1
//! ```
//!
//! `COLUMBINA_MEASURE_DXC` names a `dxcompiler.dll` (with its `dxil.dll` beside it) for the
//! cases of DXC, as the package of the desktop brings them; `COLUMBINA_MEASURE_KINDS` (e.g.
//! `layer,yuv`), `COLUMBINA_MEASURE_VARIANTS` (`plain,masked`; also `qualified`, each corrector
//! with a qualifier that keeps every pixel), `COLUMBINA_MEASURE_MOST` (12),
//! `COLUMBINA_MEASURE_RUNS` (3) and `COLUMBINA_MEASURE_COMPILERS` (`fxc,dxc`) narrow it. Two rows
//! in a row of which no run was right end their series. The table of 2026-12-04 is in
//! `columbina_compose::software`.

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use columbina_compose::grade::{evaluate, GradeOptions, NoLuts, Prepared};
use columbina_compose::plane::{Plane, PlaneFormat};
use columbina_compose::software::{self, Compiler, Drawn, Refusal};
use columbina_compose::yuv::native_of;
use columbina_compose::{
    card_for_tests, ComposeError, Compositor, Correctors, Gpu, LayerColor, Preference, Scene,
    SceneLayer, Source, Stage, Target, Transform, Watch, COMPILER_VARIABLE,
};
use columbina_media::Picture;
use columbina_model::grade::ai::{MagicMask, MaskClick, MaskObject};
use columbina_model::grade::{Grade, Link, Node, NodeKind, Port, Qualifier, OUTPUT, SOURCE};

/// How far a channel drawn may be from what the processor makes: a few steps of a half float at
/// 0.5, with the roundings of a dozen correctors. What WARP draws wrong is black, or tenths off.
const CLOSE: f32 = 4e-3;

/// The side of the frames drawn, in pixels.
const SIDE: u32 = 8;

/// The colour of the layer of `layer` and `stage`.
const GREY: [f32; 3] = [0.4, 0.4, 0.4];

/// How long a case may take before its process is stopped: WARP compiles a shader of twelve
/// correctors in seconds.
const TIMEOUT: Duration = Duration::from_secs(240);

/// The variable that tells a run of this executable which case it is to draw.
const CASE: &str = "COLUMBINA_MEASURE_CASE";

/// What begins the line on which a case says how it came out.
const SAID: &str = "measured-case:";

/// The test that draws one case, which the measurement runs in a process of its own.
const ONE_CASE: &str = "one_case_of_the_measurement";

/// The node `id`, a corrector that raises red by a hundredth (an Offset of 25 raises nothing,
/// and each point above it a hundredth): `plain`, with a Magic Mask where `masked`, or with a
/// qualifier that keeps every pixel where `qualified`.
fn node(id: &str, variant: &str) -> Node {
    let mut node = Node::corrector(id);
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.primaries.offset.r = 26.0.into();
        if variant == "qualified" {
            corrector.qualifier = Some(Qualifier::default());
        }
        if variant == "masked" {
            corrector.magic_mask = Some(MagicMask {
                objects: vec![MaskObject {
                    id: "o1".into(),
                    clicks: vec![MaskClick {
                        frame: 0,
                        x: 0.5,
                        y: 0.5,
                        add: true,
                    }],
                    strokes: Vec::new(),
                }],
                ..MagicMask::default()
            });
        }
    }
    node
}

/// `count` correctors one after another, from the source to the output.
fn serial(count: usize, variant: &str) -> Grade {
    let mut ids: Vec<String> = vec![SOURCE.into()];
    ids.extend((0..count).map(|n| format!("n{n}")));
    ids.push(OUTPUT.into());
    let nodes = ids[1..=count].iter().map(|id| node(id, variant)).collect();
    let links = ids
        .windows(2)
        .map(|pair| Link {
            from: pair[0].clone(),
            to: pair[1].clone(),
            kind: Port::Rgb,
            input: 0,
        })
        .collect();
    let mut grade = Grade { nodes, links };
    grade.sort_links();
    assert!(grade.is_complete());
    grade
}

/// A whole matte of `SIDE` × `SIDE`.
fn matte(id: u64) -> Arc<Plane> {
    Arc::new(Plane {
        id,
        width: SIDE,
        height: SIDE,
        format: PlaneFormat::R8,
        bytes: vec![255; (SIDE * SIDE) as usize].into(),
    })
}

/// A picture of 8 bits, 4:2:0, of one grey.
fn grey_picture() -> Source {
    let stride = (SIDE as usize).next_multiple_of(64);
    let rows = SIDE as usize;
    Source::Picture(
        Arc::new(native_of(Picture {
            frame: 0,
            width: SIDE,
            height: SIDE,
            bits: 8,
            luma: vec![110; stride * rows],
            chroma: vec![128; stride * rows.div_ceil(2)],
            luma_stride: stride,
            chroma_stride: stride,
        })),
        0,
    )
}

/// A scene of one layer of `source` graded by `layer`, and of the timeline grade `timeline`.
fn scene(source: Source, layer: Stage, timeline: Stage) -> Scene {
    Scene {
        width: SIDE,
        height: SIDE,
        layers: vec![SceneLayer {
            source,
            transform: Transform::NONE,
            opacity: 1.0,
            color: LayerColor {
                grade: layer,
                ..LayerColor::default()
            },
            crop: columbina_compose::Crop::NONE,
            composite: columbina_compose::Composite::Normal,
        }],
        grade: timeline,
        ..Scene::default()
    }
}

/// The pixels of `scene` drawn, R, G, B and A of each.
fn drawn(gpu: &Arc<Gpu>, compositor: &mut Compositor, scene: &Scene) -> Result<Vec<f32>, String> {
    let target = Target::preview(gpu, SIDE, SIDE).map_err(|error| error.to_string())?;
    compositor
        .render(scene, &target)
        .map_err(|error| error.to_string())?;
    target.read_floats().map_err(|error| error.to_string())
}

/// The kinds of the cases.
const KINDS: [&str; 3] = ["layer", "yuv", "stage"];

/// What draws the program of a case of `kind`.
fn drawn_by(kind: &str) -> Drawn {
    match kind {
        "layer" => Drawn::Layer,
        "yuv" => Drawn::Picture,
        _ => Drawn::Timeline,
    }
}

/// The variants of correctors measured: plain, with a Magic Mask, or with a qualifier.
const VARIANTS: [&str; 3] = ["plain", "masked", "qualified"];

/// The most correctors that the software adapter draws, with the shaders of `compiler`, in a case
/// of `kind` of correctors of `variant`.
fn bound(compiler: Compiler, kind: &str, variant: &str) -> usize {
    software::most(
        compiler,
        drawn_by(kind),
        Correctors {
            all: 1,
            qualified: usize::from(variant == "qualified"),
            with_models: usize::from(variant == "masked"),
        },
    )
}

/// The stage of `count` correctors of `variant`, each Magic Mask given a whole matte.
fn graded(count: usize, variant: &str) -> Stage {
    let options = GradeOptions::default();
    if variant == "masked" {
        let prepared = Prepared::new(&serial(count, variant), &options, &NoLuts);
        let planes: Vec<Arc<Plane>> = (0..count as u64).map(|id| matte(100 + id)).collect();
        Stage {
            ops: prepared.ops_with(0.0, &|node, _| {
                let at: usize = node.strip_prefix('n')?.parse().ok()?;
                planes.get(at).cloned()
            }),
        }
    } else {
        Stage {
            ops: Prepared::new(&serial(count, variant), &options, &NoLuts)
                .ops_at(0.0)
                .collect(),
        }
    }
}

/// The scene of a case of `kind`, with `grade` where that kind has it; none to draw it without.
fn case_scene(kind: &str, grade: Option<Stage>) -> Scene {
    let grade = grade.unwrap_or_default();
    let colour = || Source::Color([GREY[0], GREY[1], GREY[2], 1.0]);
    match kind {
        "layer" => scene(colour(), grade, Stage::default()),
        "yuv" => scene(grey_picture(), grade, Stage::default()),
        _ => scene(colour(), Stage::default(), grade),
    }
}

/// What a case of `kind` of `count` correctors of `variant` is to draw: what the processor makes
/// of what is graded, the colour, or the picture as `gpu` draws it without a grade. A Magic Mask
/// of a whole matte corrects as a node without it does.
fn wanted(
    gpu: &Arc<Gpu>,
    compositor: &mut Compositor,
    kind: &str,
    count: usize,
    variant: &str,
) -> Result<[f32; 3], String> {
    let base = if kind == "yuv" {
        let pixels = drawn(gpu, compositor, &case_scene(kind, None))?;
        [pixels[0], pixels[1], pixels[2]]
    } else {
        GREY
    };
    let variant = if variant == "masked" {
        "plain"
    } else {
        variant
    };
    Ok(evaluate(
        &serial(count, variant),
        0.0,
        &GradeOptions::default(),
        base,
    ))
}

/// How far the pixels drawn are from `wanted` (and from opaque) at most, and that pixel: NaN is
/// as far as can be.
fn farthest(pixels: &[f32], wanted: [f32; 3]) -> (f32, [f32; 4]) {
    let mut worst = 0.0_f32;
    let mut worst_pixel = [0.0; 4];
    for pixel in pixels.as_chunks::<4>().0 {
        let off = (0..3)
            .map(|c| (pixel[c] - wanted[c]).abs())
            .chain([(pixel[3] - 1.0).abs()])
            .fold(0.0_f32, f32::max);
        if off.is_nan() || off > worst {
            worst = if off.is_nan() { f32::INFINITY } else { off };
            worst_pixel = *pixel;
        }
    }
    (worst, worst_pixel)
}

/// Draw the case `kind`, `count`, `variant` on the software adapter, and say how it came out.
fn draw_case(kind: &str, count: usize, variant: &str) -> String {
    let gpu = match Gpu::new(Preference::Software) {
        Ok(gpu) if gpu.is_software() => gpu,
        Ok(gpu) => return format!("no-software-adapter {}", gpu.name()),
        Err(error) => return format!("no-software-adapter {error}"),
    };
    let compiler = gpu
        .shader_compiler()
        .map_or("none".to_owned(), |compiler| format!("{compiler:?}"));
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    compositor.draw_long_grades_in_software();
    if !KINDS.contains(&kind) {
        return format!("unknown-kind {kind}");
    }
    let wanted = match wanted(&gpu, &mut compositor, kind, count, variant) {
        Ok(wanted) => wanted,
        Err(error) => return format!("error ungraded: {error} [{compiler}]"),
    };
    let started = Instant::now();
    let scene = case_scene(kind, Some(graded(count, variant)));
    let pixels = match drawn(&gpu, &mut compositor, &scene) {
        Ok(pixels) => pixels,
        Err(error) => {
            return format!(
                "refused-or-error {:.1}s: {error} [{compiler}]",
                started.elapsed().as_secs_f64()
            )
        }
    };
    let seconds = started.elapsed().as_secs_f64();
    let (worst, worst_pixel) = farthest(&pixels, wanted);
    let errors = gpu.uncaught_errors();
    let verdict = if worst <= CLOSE && errors.0 == 0 {
        "right"
    } else {
        "wrong"
    };
    format!(
        "{verdict} {seconds:.1}s off {worst:.5} drawn {worst_pixel:?} wanted {wanted:?} \
         errors {errors:?} [{compiler}]"
    )
}

/// The software adapter of the system, WARP on Windows; none where there is none.
fn software_adapter() -> Option<Arc<Gpu>> {
    match Gpu::new(Preference::Software) {
        Ok(gpu) => Some(gpu),
        Err(error) if cfg!(windows) => panic!("no WARP: {error}"),
        Err(error) => {
            eprintln!("skipped: no software adapter: {error}");
            None
        }
    }
}

/// What compiles the shaders of `gpu` where it is the software adapter whose grades are bounded,
/// WARP; none where it is another (llvmpipe), which draws them all.
fn bounded(gpu: &Gpu) -> Option<Compiler> {
    let compiler = gpu.shader_compiler().map(Compiler::of);
    if compiler.is_none() {
        eprintln!("skipped: the software adapter is not WARP");
    }
    compiler
}

/// The refusals that `gpu` tells, as they are told, and what listens for them.
fn refusals_of(gpu: &Gpu) -> (Arc<Mutex<Vec<Refusal>>>, Watch) {
    let told = Arc::new(Mutex::new(Vec::new()));
    let watch = gpu.when_refused({
        let told = Arc::clone(&told);
        move |refusal: &Refusal| told.lock().unwrap().push(refusal.clone())
    });
    (told, watch)
}

#[test]
fn a_grade_longer_than_the_software_adapter_draws_is_refused_there_and_told_once() {
    let Some(gpu) = software_adapter() else {
        return;
    };
    assert!(gpu.is_software());
    let Some(compiler) = bounded(&gpu) else {
        return;
    };
    let (told, _watch) = refusals_of(&gpu);
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    let mut messages: Vec<String> = Vec::new();
    for kind in KINDS {
        for variant in VARIANTS {
            let most = bound(compiler, kind, variant);
            let scene = case_scene(kind, Some(graded(most + 1, variant)));
            let target = Target::preview(&gpu, SIDE, SIDE).unwrap();
            let refused = compositor.render(&scene, &target).unwrap_err();
            let message = match (kind, refused) {
                ("stage", ComposeError::Color(message))
                | ("layer" | "yuv", ComposeError::Layer { layer: 0, message }) => message,
                (kind, other) => panic!("{kind}: {other:?}"),
            };
            assert!(
                message.starts_with(&format!(
                    "without a graphics card, a grade of more than {most} correctors"
                )),
                "{message}"
            );
            assert!(message.contains(&format!("has {}:", most + 1)), "{message}");
            // Asked again, here and by another compositor, it is refused as it was, and the
            // process goes on.
            assert!(compositor.render(&scene, &target).is_err());
            let mut other = Compositor::new(Arc::clone(&gpu));
            assert!(other.render(&scene, &target).is_err());
            if !messages.contains(&message) {
                messages.push(message.clone());
            }
            let told = told.lock().unwrap();
            let last = told.last().expect("told");
            assert_eq!(
                (last.drawn, last.correctors, last.most, &last.message),
                (drawn_by(kind), most + 1, most, &message)
            );
        }
    }
    // Each refusal once, however often and wherever it was met.
    let told: Vec<String> = told
        .lock()
        .unwrap()
        .iter()
        .map(|refusal| refusal.message.clone())
        .collect();
    assert_eq!(told, messages);
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn a_grade_as_long_as_the_software_adapter_draws_is_drawn_there_right() {
    let Some(gpu) = software_adapter() else {
        return;
    };
    let Some(compiler) = bounded(&gpu) else {
        return;
    };
    let (told, _watch) = refusals_of(&gpu);
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    for kind in KINDS {
        for variant in VARIANTS {
            let most = bound(compiler, kind, variant);
            let wanted = wanted(&gpu, &mut compositor, kind, most, variant).unwrap();
            let scene = case_scene(kind, Some(graded(most, variant)));
            let pixels = drawn(&gpu, &mut compositor, &scene).unwrap();
            let (off, pixel) = farthest(&pixels, wanted);
            assert!(
                off <= CLOSE,
                "{kind}, {most} correctors {variant}: {pixel:?}, not {wanted:?}"
            );
        }
    }
    assert!(told.lock().unwrap().is_empty());
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
fn a_card_draws_grades_longer_than_the_software_adapter_does() {
    let Some(gpu) = card_for_tests() else { return };
    let (told, _watch) = refusals_of(&gpu);
    let mut compositor = Compositor::new(Arc::clone(&gpu));
    // With the bounds of the compiler of its shaders, and of FXC where it does not draw with
    // Direct3D 12.
    let compiler = gpu.shader_compiler().map_or(Compiler::Fxc, Compiler::of);
    for kind in KINDS {
        for variant in VARIANTS {
            let count = bound(compiler, kind, variant) + 4;
            let wanted = wanted(&gpu, &mut compositor, kind, count, variant).unwrap();
            let scene = case_scene(kind, Some(graded(count, variant)));
            let pixels = drawn(&gpu, &mut compositor, &scene).unwrap();
            let (off, pixel) = farthest(&pixels, wanted);
            assert!(off <= CLOSE, "{kind}, {variant}: {pixel:?}, not {wanted:?}");
        }
    }
    assert!(told.lock().unwrap().is_empty());
    assert_eq!(gpu.uncaught_errors(), (0, None));
}

#[test]
#[ignore = "one case of the measurement below, which runs it in a process of its own"]
fn one_case_of_the_measurement() {
    let Ok(case) = std::env::var(CASE) else {
        eprintln!("skipped: run by the measurement, with {CASE}");
        return;
    };
    let mut parts = case.split(',');
    let kind = parts.next().unwrap_or_default().to_owned();
    let count: usize = parts.next().and_then(|n| n.parse().ok()).unwrap_or(1);
    let variant = parts.next().unwrap_or("plain").to_owned();
    let outcome = draw_case(&kind, count, &variant);
    // On a line of its own: the harness writes the name of the test before it.
    println!();
    println!("{SAID} {outcome}");
}

/// How a case came out, as the measurement sees it.
#[derive(Clone, Debug, PartialEq)]
enum Outcome {
    Right,
    Wrong(String),
    Refused(String),
    Ended(String),
    Hung,
    Other(String),
}

impl Outcome {
    fn short(&self) -> &'static str {
        match self {
            Outcome::Right => "right",
            Outcome::Wrong(_) => "WRONG",
            Outcome::Refused(_) => "refused",
            Outcome::Ended(_) => "ENDED",
            Outcome::Hung => "HUNG",
            Outcome::Other(_) => "other",
        }
    }
}

/// Run `case` in a process of its own, with the shaders compiled by `compiler` (`fxc`, or the
/// path of a `dxcompiler.dll`).
fn run_case(executable: &Path, case: &str, compiler: &str) -> (Outcome, String) {
    let mut child = Command::new(executable)
        .args([
            ONE_CASE,
            "--exact",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .env(CASE, case)
        .env(COMPILER_VARIABLE, compiler)
        .env_remove("COLUMBINA_TEST_ADAPTER")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("the executable of the test runs again");
    let mut out = child.stdout.take().expect("piped");
    let mut err = child.stderr.take().expect("piped");
    let reading = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = out.read_to_string(&mut text);
        text
    });
    let reading_errors = std::thread::spawn(move || {
        let mut text = String::new();
        let _ = err.read_to_string(&mut text);
        text
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().expect("the case is waited for") {
            break Some(status);
        }
        if started.elapsed() > TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let text = reading.join().unwrap_or_default();
    let errors = reading_errors.join().unwrap_or_default();
    let said = text
        .lines()
        .find_map(|line| line.find(SAID).map(|at| &line[at + SAID.len()..]))
        .map(|said| said.trim().to_owned());
    let Some(status) = status else {
        return (Outcome::Hung, said.unwrap_or_default());
    };
    let code = status
        .code()
        .map_or("a signal".to_owned(), |code| format!("{code:#x}"));
    let outcome = match &said {
        Some(said) if status.success() && said.starts_with("right") => Outcome::Right,
        Some(said) if status.success() && said.starts_with("wrong") => Outcome::Wrong(said.clone()),
        Some(said) if status.success() && said.starts_with("refused-or-error") => {
            Outcome::Refused(said.clone())
        }
        Some(said) if status.success() => Outcome::Other(said.clone()),
        _ => {
            let last = errors.lines().rev().find(|line| !line.trim().is_empty());
            Outcome::Ended(format!("exit {code}: {}", last.unwrap_or("")))
        }
    };
    (outcome, said.unwrap_or_default())
}

/// The value of the variable `name`, or `default`.
fn variable(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_owned())
}

#[test]
#[ignore = "a measurement, by hand, in release: see the module"]
fn the_correctors_that_the_software_adapter_holds_are_measured() {
    let executable = std::env::current_exe().expect("the executable of the test");
    let most: usize = variable("COLUMBINA_MEASURE_MOST", "12")
        .parse()
        .expect("a number");
    let runs: usize = variable("COLUMBINA_MEASURE_RUNS", "3")
        .parse()
        .expect("a number");
    let kinds = variable("COLUMBINA_MEASURE_KINDS", "layer,yuv,stage");
    let variants = variable("COLUMBINA_MEASURE_VARIANTS", "plain,masked");
    let dxc = std::env::var("COLUMBINA_MEASURE_DXC").ok();
    let mut compilers = Vec::new();
    for name in variable("COLUMBINA_MEASURE_COMPILERS", "fxc,dxc").split(',') {
        match (name, &dxc) {
            ("fxc", _) => compilers.push(("fxc", "fxc".to_owned())),
            ("dxc", Some(path)) => compilers.push(("dxc", path.clone())),
            ("dxc", None) => println!("no COLUMBINA_MEASURE_DXC: the cases of DXC are not run"),
            (other, _) => panic!("no compiler {other}"),
        }
    }
    let mut summary = Vec::new();
    for (name, compiler) in &compilers {
        for kind in kinds.split(',') {
            for variant in variants.split(',') {
                let what = format!("{name} {kind} {variant}");
                // The most correctors of which every case of every number up to it was right.
                let mut held = 0;
                let mut all_right = true;
                let mut failed_in_a_row = 0;
                let mut first_failure = None;
                for count in 1..=most {
                    let case = format!("{kind},{count},{variant}");
                    let started = Instant::now();
                    let outcomes: Vec<(Outcome, String)> = (0..runs)
                        .map(|_| run_case(&executable, &case, compiler))
                        .collect();
                    let right = outcomes
                        .iter()
                        .filter(|(o, _)| *o == Outcome::Right)
                        .count();
                    let marks: Vec<&str> = outcomes.iter().map(|(o, _)| o.short()).collect();
                    println!(
                        "row {what} n={count}: {right}/{runs} right [{}] in {:.1}s",
                        marks.join(" "),
                        started.elapsed().as_secs_f64()
                    );
                    for (outcome, said) in &outcomes {
                        match outcome {
                            Outcome::Right => println!("    {said}"),
                            other => println!("    {other:?}"),
                        }
                    }
                    if right == runs && all_right {
                        held = count;
                    } else {
                        all_right = false;
                        first_failure.get_or_insert(count);
                    }
                    failed_in_a_row = if right == 0 { failed_in_a_row + 1 } else { 0 };
                    if failed_in_a_row == 2 {
                        break;
                    }
                }
                summary.push(format!(
                    "{what}: every run right up to {held}; first failure at {}",
                    first_failure.map_or("none".to_owned(), |n| n.to_string())
                ));
            }
        }
    }
    println!("summary of the measurement ({runs} runs each):");
    for line in &summary {
        println!("  {line}");
    }
}

//! The database of Lensfun read: its cameras, its lenses and their calibrations, from every
//! `*.xml` of the folders given, as its documentation describes the format (`dbformat`,
//! `el_lens`, `elem_calibration`, and the schema `lensfun-database.xsd` of version 2).
//!
//! What is read of a file: `<lensdatabase>` and in it each `<mount>` (`<name>`, `<compat>`),
//! `<camera>` (`<maker>`, `<model>`, `<variant>`, `<mount>`, `<cropfactor>`) and `<lens>`
//! (`<maker>`, `<model>`, `<mount>`, `<cropfactor>`, `<aspect-ratio>` as a number or `4:3`,
//! `<type>`, and `<calibration>` with its `<distortion>`, `<tca>` and `<vignetting>`). A name
//! with a `lang` is a name to show; those without one are those that a camera or a lens is known
//! by, as Lensfun takes them. What is not known (the `acm` models, `<crop>`, `<focal>` and
//! `<aperture>` of a lens, `real-focal`) is passed over; a file that is not XML, that is not safe
//! to parse ([`clavilux_model::xml`]) or that is not a database is passed over whole and
//! counted. A later file says again what an earlier one said of a lens of the same maker and
//! model, and wins, as Lensfun lets its user's folder win.
//!
//! # Matching
//!
//! A camera is found by its maker and its model as the EXIF writes them: each compared without
//! case and with runs of spaces made one, first whole, then as the same set of words. A lens is
//! found by the name that the EXIF gives it: both names are cut into words (runs of letters, of
//! digits with their point; `EF24-105mm` is `ef 24 105 mm`), the words of the lens's maker are
//! taken out of both, and the lens is a match where the numbers of both are the same (so that a
//! 24-70 is never a 24-105) and most of their words are: its score is the words that both have
//! over the words that either has, at least one half. Where the camera is known, only lenses of
//! its mount or of a mount that its mount takes (`<compat>`) count; a camera with a fixed lens
//! has a mount of its own, and its lenses are found by that mount alone where the EXIF names no
//! lens. Among lenses of the same score the one measured on the crop factor nearest the
//! camera's wins.
//!
//! # Interpolation
//!
//! The documentation says that the library interpolates between the focal lengths measured,
//! and for vignetting between focal lengths, apertures and distances, but not how. Here:
//! distortion and TCA are taken linearly between the two focal lengths measured either side of
//! the one asked for (the nearest where it is beyond them, or where the two are of another
//! model); vignetting linearly in the focal length, then in the aperture by its stops
//! (`log₂ N`), then in the distance by its inverse (`1/d`, so that far away is near infinity),
//! each between the two values measured either side, those measured at the nearest of the
//! others where an aperture or a distance is not measured at it.

use std::path::{Path, PathBuf};

use clavilux_model::xml;

use super::models::{Distortion, Tca, Vignetting};

/// The folders that the database of Lensfun is read from, those that are there, in the order
/// that they are read: the `lensfun` folder of the app's resources (beside the folder of the
/// engine's program, as the packaged app brings `resources/engine`), then `lensfun` in the
/// user's folder of Clavilux (`home`), whose files win; or, where `CLAVILUX_LENSFUN` is set,
/// the absolute folders that it names, in its order, alone.
#[must_use]
pub fn folders(home: Option<&Path>) -> Vec<PathBuf> {
    if let Some(named) = std::env::var_os("CLAVILUX_LENSFUN").filter(|value| !value.is_empty()) {
        return std::env::split_paths(&named)
            .filter(|path| path.is_absolute() && path.is_dir())
            .collect();
    }
    let bundled = std::env::current_exe().ok().and_then(|exe| {
        exe.parent()
            .and_then(Path::parent)
            .map(|resources| resources.join("lensfun"))
    });
    bundled
        .into_iter()
        .chain(home.map(|home| home.join("lensfun")))
        .filter(|path| path.is_dir())
        .collect()
}

/// A mount, and the mounts whose lenses it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Mount {
    pub name: String,
    pub compat: Vec<String>,
}

/// A camera of the database.
#[derive(Clone, Debug, PartialEq)]
pub struct Camera {
    /// The names of its maker that it is known by (without a language), the first first.
    pub makers: Vec<String>,
    /// The names of its model that it is known by.
    pub models: Vec<String>,
    pub variant: Option<String>,
    pub mount: String,
    pub crop_factor: f64,
}

/// What a lens is made for: Lensfun's `<type>`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Projection {
    #[default]
    Rectilinear,
    /// A fisheye of any of Lensfun's projections; its distortion is taken out within that
    /// projection, which is not changed.
    Fisheye,
}

/// A calibration of vignetting: where it was measured, and its model.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct VignettingAt {
    pub focal: f64,
    pub aperture: f64,
    pub distance: f64,
    pub model: Vignetting,
}

/// A lens of the database, with its calibrations.
#[derive(Clone, Debug, PartialEq)]
pub struct Lens {
    /// The name of its maker that it is shown and named by (the first without a language).
    pub maker: String,
    /// The name of its model, so.
    pub model: String,
    /// Every name of its model, with a language or not, for matching.
    pub models: Vec<String>,
    pub mounts: Vec<String>,
    /// The crop factor of the camera that it was measured on.
    pub crop_factor: Option<f64>,
    /// The longer side of that camera's picture over its shorter: 1.5 where it is not said.
    pub aspect: f64,
    pub projection: Projection,
    /// Its calibrations of distortion, by focal length, in their order.
    pub distortion: Vec<(f64, Distortion)>,
    /// Its calibrations of TCA, by focal length.
    pub tca: Vec<(f64, Tca)>,
    pub vignetting: Vec<VignettingAt>,
}

impl Lens {
    /// Whether it is the same lens as `other`, measured on the same crop factor: what a later
    /// file says again of it. A lens measured on two crop factors is two lenses of the database.
    #[must_use]
    pub fn same_as(&self, other: &Lens) -> bool {
        let crop = match (self.crop_factor, other.crop_factor) {
            (Some(a), Some(b)) => a.total_cmp(&b).is_eq(),
            (None, None) => true,
            _ => false,
        };
        self.maker == other.maker && self.model == other.model && crop
    }

    /// Whether it has a calibration of anything.
    #[must_use]
    pub fn calibrated(&self) -> bool {
        !(self.distortion.is_empty() && self.tca.is_empty() && self.vignetting.is_empty())
    }
}

/// The database read.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Database {
    pub mounts: Vec<Mount>,
    pub cameras: Vec<Camera>,
    pub lenses: Vec<Lens>,
    /// How many files were read, and how many were passed over as not a database.
    pub files: usize,
    pub refused: usize,
}

impl Database {
    /// Every `*.xml` of `folders`, each folder's files in the order of their names.
    #[must_use]
    pub fn load(folders: &[PathBuf]) -> Database {
        let mut database = Database::default();
        for folder in folders {
            let Ok(entries) = std::fs::read_dir(folder) else {
                continue;
            };
            let mut files: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| {
                    path.extension()
                        .is_some_and(|extension| extension.eq_ignore_ascii_case("xml"))
                })
                .collect();
            files.sort();
            for file in files {
                match std::fs::read_to_string(&file) {
                    Ok(text) => database.add_xml(&text),
                    Err(_) => database.refused += 1,
                }
            }
        }
        database
    }

    /// Whether it holds no lens.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.lenses.is_empty()
    }

    /// Read the database of `text` into it; where it is not one, count it as passed over.
    pub fn add_xml(&mut self, text: &str) {
        let options = roxmltree::ParsingOptions {
            allow_dtd: true,
            ..roxmltree::ParsingOptions::default()
        };
        let parsed = xml::check(text)
            .ok()
            .and_then(|()| roxmltree::Document::parse_with_options(text, options).ok());
        let Some(document) = parsed else {
            self.refused += 1;
            return;
        };
        let root = document.root_element();
        if !root.has_tag_name("lensdatabase") {
            self.refused += 1;
            return;
        }
        self.files += 1;
        for node in root.children().filter(roxmltree::Node::is_element) {
            match node.tag_name().name() {
                "mount" => {
                    if let Some(mount) = mount_of(node) {
                        self.mounts.retain(|known| known.name != mount.name);
                        self.mounts.push(mount);
                    }
                }
                "camera" => {
                    if let Some(camera) = camera_of(node) {
                        self.cameras.push(camera);
                    }
                }
                "lens" => {
                    if let Some(lens) = lens_of(node) {
                        self.lenses.retain(|known| !known.same_as(&lens));
                        self.lenses.push(lens);
                    }
                }
                _ => {}
            }
        }
    }

    /// The camera of maker `maker` and model `model`, as the EXIF writes them.
    #[must_use]
    pub fn camera(&self, maker: &str, model: &str) -> Option<&Camera> {
        let (maker, model) = (spaced(maker), spaced(model));
        let whole = self.cameras.iter().rev().find(|camera| {
            camera.makers.iter().any(|known| spaced(known) == maker)
                && camera.models.iter().any(|known| spaced(known) == model)
        });
        whole.or_else(|| {
            let (makers, models) = (word_set(&maker), word_set(&model));
            self.cameras.iter().rev().find(|camera| {
                camera.makers.iter().any(|known| word_set(known) == makers)
                    && camera.models.iter().any(|known| word_set(known) == models)
            })
        })
    }

    /// The mounts whose lenses a camera of mount `mount` takes: its own and those of its
    /// `<compat>`.
    #[must_use]
    pub fn mounts_of(&self, mount: &str) -> Vec<String> {
        let mut mounts = vec![mount.to_owned()];
        if let Some(known) = self.mounts.iter().find(|known| known.name == mount) {
            mounts.extend(known.compat.iter().cloned());
        }
        mounts
    }

    /// The lens of the database named so, by its maker and its model as the database writes
    /// them (without case); of those measured on several crop factors, the one nearest `crop`
    /// where it is known, else the first.
    #[must_use]
    pub fn named(&self, maker: &str, model: &str, crop: Option<f64>) -> Option<&Lens> {
        let (maker, model) = (spaced(maker), spaced(model));
        let distance = |lens: &Lens| match (crop, lens.crop_factor) {
            (Some(crop), Some(of)) => (crop - of).abs(),
            _ => 0.0,
        };
        self.lenses
            .iter()
            .filter(|lens| spaced(&lens.maker) == maker && spaced(&lens.model) == model)
            .min_by(|a, b| distance(a).total_cmp(&distance(b)))
    }

    /// The lenses that the name `name` of the EXIF matches, of a camera `camera` where it is
    /// known, with their scores, the best first (see the matching in the head of this module).
    /// Where `name` is none, the lenses of the camera's own mount, each of score 1: the lens of a
    /// camera with a fixed lens, whose mount is its own.
    #[must_use]
    pub fn matches(&self, camera: Option<&Camera>, name: Option<&str>) -> Vec<(&Lens, f64)> {
        let mounts = camera.map(|camera| self.mounts_of(&camera.mount));
        let fits = |lens: &Lens| {
            mounts
                .as_ref()
                .is_none_or(|mounts| lens.mounts.iter().any(|mount| mounts.contains(mount)))
        };
        let mut found: Vec<(&Lens, f64)> = match name {
            Some(name) => self
                .lenses
                .iter()
                .filter(|lens| fits(lens))
                .filter_map(|lens| {
                    lens.models
                        .iter()
                        .map(|model| score(name, model, &lens.maker))
                        .fold(None, |best: Option<f64>, one| match (best, one) {
                            (Some(best), Some(one)) => Some(best.max(one)),
                            (best, one) => best.or(one),
                        })
                        .map(|score| (lens, score))
                })
                .collect(),
            None => match camera {
                Some(camera) => self
                    .lenses
                    .iter()
                    .filter(|lens| lens.mounts.contains(&camera.mount))
                    .map(|lens| (lens, 1.0))
                    .collect(),
                None => Vec::new(),
            },
        };
        if found.is_empty() && name.is_some() {
            if let Some(body) = camera.filter(|body| {
                body.mount.starts_with(|ch: char| ch.is_ascii_lowercase())
                    && self
                        .mounts
                        .iter()
                        .find(|mount| mount.name == body.mount)
                        .is_some_and(|mount| mount.compat.is_empty())
            }) {
                let fixed: Vec<_> = self
                    .lenses
                    .iter()
                    .filter(|lens| lens.mounts.contains(&body.mount))
                    .collect();
                if fixed.iter().all(|lens| {
                    lens.mounts
                        .iter()
                        .all(|mount| mount.starts_with(|ch: char| ch.is_ascii_lowercase()))
                }) {
                    found.extend(fixed.into_iter().map(|lens| (lens, 1.0)));
                }
            }
        }
        let crop = camera.map(|camera| camera.crop_factor);
        let distance = |lens: &Lens| match (crop, lens.crop_factor) {
            (Some(crop), Some(of)) => (crop - of).abs(),
            _ => 0.0,
        };
        let native = |lens: &Lens| {
            camera.map(|body| {
                (
                    body.makers
                        .iter()
                        .any(|name| name.eq_ignore_ascii_case(&lens.maker)),
                    lens.mounts.contains(&body.mount),
                )
            })
        };
        found.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| native(b.0).cmp(&native(a.0)))
                .then(distance(a.0).total_cmp(&distance(b.0)))
        });
        found
    }
}

/// `text` without case, its runs of white space made one space, trimmed.
fn spaced(text: &str) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

/// The words of `text`, without case, as a sorted list.
fn word_set(text: &str) -> Vec<String> {
    let mut words = words(text);
    words.sort();
    words.dedup();
    words
}

/// The words of a name: runs of letters, and runs of digits with the points between them,
/// without case; `EF24-105mm f/4L` is `ef 24 105 mm f 4 l`, and `24.0` is `24`.
#[must_use]
pub fn words(text: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut digits = false;
    for c in text.chars().flat_map(char::to_lowercase) {
        let digit = c.is_ascii_digit() || (c == '.' && digits && !word.is_empty());
        let letter = c.is_alphabetic();
        let parts = (digit && !digits) || (letter && digits) || !(digit || letter);
        if parts && !word.is_empty() {
            words.push(tidy(&std::mem::take(&mut word)));
        }
        if digit || letter {
            word.push(c);
            digits = digit;
        }
    }
    if !word.is_empty() {
        words.push(tidy(&word));
    }
    words.retain(|word| !word.is_empty());
    words
}

/// A word without a point at its end, and a number without the zeros after its point that say
/// nothing (`24.0` is `24`, as Nikon writes its focal lengths).
fn tidy(word: &str) -> String {
    let word = word.trim_end_matches('.');
    if numeric(word) && word.contains('.') {
        word.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        word.to_owned()
    }
}

/// Whether a word is a number.
fn numeric(word: &str) -> bool {
    word.starts_with(|c: char| c.is_ascii_digit())
}

/// How well the lens of the EXIF named `name` is the lens of the database named `model` of the
/// maker `maker`: the words that both have over the words that either has, the maker's words
/// taken out of both; none where their numbers are not the same, or less than half are.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of the words of a name, a few tens"
)]
fn score(name: &str, model: &str, maker: &str) -> Option<f64> {
    let makers = words(maker);
    let of = |text: &str| -> Vec<String> {
        words(text)
            .into_iter()
            .filter(|word| !makers.contains(word))
            .collect()
    };
    let (mut given, mut known) = (of(name), of(model));
    if given.is_empty() || known.is_empty() {
        return None;
    }
    let numbers = |words: &[String]| -> Vec<String> {
        let mut numbers: Vec<String> = words.iter().filter(|word| numeric(word)).cloned().collect();
        numbers.sort();
        numbers
    };
    if numbers(&given) != numbers(&known) {
        return None;
    }
    given.sort();
    known.sort();
    // The words that both have, each as often as the one that has it fewer times.
    let mut both = 0_usize;
    let mut rest = known.clone();
    for word in &given {
        if let Some(at) = rest.iter().position(|other| other == word) {
            rest.remove(at);
            both += 1;
        }
    }
    let either = given.len() + known.len() - both;
    let score = both as f64 / either as f64;
    (score >= 0.5).then_some(score)
}

/// The names of the children `tag` of `node` that are without a language, then those with one.
fn names(node: roxmltree::Node<'_, '_>, tag: &str) -> (Vec<String>, Vec<String>) {
    let mut plain = Vec::new();
    let mut other = Vec::new();
    for child in node.children().filter(|child| child.has_tag_name(tag)) {
        let Some(text) = child.text().map(str::trim).filter(|text| !text.is_empty()) else {
            continue;
        };
        if child.attribute("lang").is_some() {
            other.push(text.to_owned());
        } else {
            plain.push(text.to_owned());
        }
    }
    (plain, other)
}

/// The text of the first child `tag` of `node`.
fn text_of(node: roxmltree::Node<'_, '_>, tag: &str) -> Option<String> {
    node.children()
        .find(|child| child.has_tag_name(tag))
        .and_then(|child| child.text())
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// A number more than 0 of the text of the first child `tag` of `node`.
fn positive_of(node: roxmltree::Node<'_, '_>, tag: &str) -> Option<f64> {
    text_of(node, tag)
        .and_then(|text| text.parse::<f64>().ok())
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn mount_of(node: roxmltree::Node<'_, '_>) -> Option<Mount> {
    let (plain, other) = names(node, "name");
    let name = plain.into_iter().chain(other).next()?;
    let compat = node
        .children()
        .filter(|child| child.has_tag_name("compat"))
        .filter_map(|child| child.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect();
    Some(Mount { name, compat })
}

fn camera_of(node: roxmltree::Node<'_, '_>) -> Option<Camera> {
    let (makers, _) = names(node, "maker");
    let (mut models, shown) = names(node, "model");
    models.extend(shown);
    if makers.is_empty() || models.is_empty() {
        return None;
    }
    Some(Camera {
        makers,
        models,
        variant: text_of(node, "variant"),
        mount: text_of(node, "mount")?,
        crop_factor: positive_of(node, "cropfactor")?,
    })
}

/// The aspect of `<aspect-ratio>`: a number, or `long:short`; 1.5 where it is neither.
fn aspect_of(text: Option<&str>) -> f64 {
    let Some(text) = text else {
        return 1.5;
    };
    let value = match text.split_once(':') {
        Some((long, short)) => match (long.trim().parse::<f64>(), short.trim().parse::<f64>()) {
            (Ok(long), Ok(short)) if short > 0.0 => long / short,
            _ => f64::NAN,
        },
        None => text.trim().parse::<f64>().unwrap_or(f64::NAN),
    };
    if value.is_finite() && value > 0.0 {
        // The longer over the shorter, whichever is written first.
        value.max(1.0 / value)
    } else {
        1.5
    }
}

/// A number of attribute `name` of `node`, `default` where it is not there.
fn attribute(node: roxmltree::Node<'_, '_>, name: &str, default: f64) -> Option<f64> {
    match node.attribute(name) {
        None => Some(default),
        Some(text) => text
            .trim()
            .parse::<f64>()
            .ok()
            .filter(|value| value.is_finite()),
    }
}

/// A positive number of attribute `name` of `node`, which must be there.
fn required(node: roxmltree::Node<'_, '_>, name: &str) -> Option<f64> {
    node.attribute(name)?
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn distortion_of(node: roxmltree::Node<'_, '_>) -> Option<(f64, Distortion)> {
    let focal = required(node, "focal")?;
    let model = match node.attribute("model")? {
        "poly3" => Distortion::Poly3 {
            k1: attribute(node, "k1", 0.0)?,
        },
        "poly5" => Distortion::Poly5 {
            k1: attribute(node, "k1", 0.0)?,
            k2: attribute(node, "k2", 0.0)?,
        },
        "ptlens" => Distortion::Ptlens {
            a: attribute(node, "a", 0.0)?,
            b: attribute(node, "b", 0.0)?,
            c: attribute(node, "c", 0.0)?,
        },
        _ => return None,
    };
    Some((focal, model))
}

fn tca_of(node: roxmltree::Node<'_, '_>) -> Option<(f64, Tca)> {
    let focal = required(node, "focal")?;
    let model = match node.attribute("model")? {
        "linear" => Tca::Linear {
            kr: attribute(node, "kr", 1.0)?,
            kb: attribute(node, "kb", 1.0)?,
        },
        "poly3" => Tca::Poly3 {
            red: [
                attribute(node, "vr", 1.0)?,
                attribute(node, "cr", 0.0)?,
                attribute(node, "br", 0.0)?,
            ],
            blue: [
                attribute(node, "vb", 1.0)?,
                attribute(node, "cb", 0.0)?,
                attribute(node, "bb", 0.0)?,
            ],
        },
        _ => return None,
    };
    Some((focal, model))
}

fn vignetting_of(node: roxmltree::Node<'_, '_>) -> Option<VignettingAt> {
    if node.attribute("model")? != "pa" {
        return None;
    }
    Some(VignettingAt {
        focal: required(node, "focal")?,
        aperture: required(node, "aperture")?,
        distance: required(node, "distance")?,
        model: Vignetting {
            k: [
                attribute(node, "k1", 0.0)?,
                attribute(node, "k2", 0.0)?,
                attribute(node, "k3", 0.0)?,
            ],
        },
    })
}

fn lens_of(node: roxmltree::Node<'_, '_>) -> Option<Lens> {
    let (makers, shown_makers) = names(node, "maker");
    let (plain, shown) = names(node, "model");
    let maker = makers.into_iter().chain(shown_makers).next()?;
    let model = plain.first().or_else(|| shown.first())?.clone();
    let models: Vec<String> = plain.into_iter().chain(shown).collect();
    let mounts: Vec<String> = node
        .children()
        .filter(|child| child.has_tag_name("mount"))
        .filter_map(|child| child.text())
        .map(|text| text.trim().to_owned())
        .filter(|text| !text.is_empty())
        .collect();
    let projection = match text_of(node, "type").as_deref() {
        None | Some("rectilinear") => Projection::Rectilinear,
        Some(_) => Projection::Fisheye,
    };
    let mut lens = Lens {
        maker,
        model,
        models,
        mounts,
        crop_factor: positive_of(node, "cropfactor"),
        aspect: aspect_of(text_of(node, "aspect-ratio").as_deref()),
        projection,
        distortion: Vec::new(),
        tca: Vec::new(),
        vignetting: Vec::new(),
    };
    for calibration in node
        .children()
        .filter(|child| child.has_tag_name("calibration"))
    {
        for entry in calibration.children().filter(roxmltree::Node::is_element) {
            match entry.tag_name().name() {
                "distortion" => lens.distortion.extend(distortion_of(entry)),
                "tca" => lens.tca.extend(tca_of(entry)),
                "vignetting" => lens.vignetting.extend(vignetting_of(entry)),
                _ => {}
            }
        }
    }
    lens.distortion.sort_by(|a, b| a.0.total_cmp(&b.0));
    lens.tca.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some(lens)
}

/// Where `x` lies among `values` (sorted, each once): the two either side and how far it is from
/// the first to the second, from 0 to 1; the nearest twice where it is beyond them.
fn bracket(values: &[f64], x: f64) -> Option<(usize, usize, f64)> {
    let last = values.len().checked_sub(1)?;
    if x <= values[0] {
        return Some((0, 0, 0.0));
    }
    if x >= values[last] {
        return Some((last, last, 0.0));
    }
    let after = values.iter().position(|value| *value >= x)?;
    let before = after.saturating_sub(1);
    let span = values[after] - values[before];
    let t = if span > 0.0 {
        (x - values[before]) / span
    } else {
        0.0
    };
    Some((before, after, t))
}

/// Linear interpolation of terms.
fn mix<const N: usize>(a: [f64; N], b: [f64; N], t: f64) -> [f64; N] {
    std::array::from_fn(|at| a[at] + (b[at] - a[at]) * t)
}

/// The distortion of `lens` at focal length `focal` (see the interpolation in the head of this
/// module).
#[must_use]
pub fn distortion_at(lens: &Lens, focal: f64) -> Option<Distortion> {
    let focals: Vec<f64> = lens.distortion.iter().map(|(at, _)| *at).collect();
    let (before, after, t) = bracket(&focals, focal)?;
    let (a, b) = (lens.distortion[before].1, lens.distortion[after].1);
    if a.same_kind(b) {
        Some(a.with_terms(mix(a.terms(), b.terms(), t)))
    } else if t < 0.5 {
        Some(a)
    } else {
        Some(b)
    }
}

/// The TCA of `lens` at focal length `focal`.
#[must_use]
pub fn tca_at(lens: &Lens, focal: f64) -> Option<Tca> {
    let focals: Vec<f64> = lens.tca.iter().map(|(at, _)| *at).collect();
    let (before, after, t) = bracket(&focals, focal)?;
    let (a, b) = (lens.tca[before].1, lens.tca[after].1);
    if a.same_kind(b) {
        Some(a.with_terms(mix(a.terms(), b.terms(), t)))
    } else if t < 0.5 {
        Some(a)
    } else {
        Some(b)
    }
}

/// The values of `of` among `entries`, sorted, each once.
fn distinct(entries: &[VignettingAt], of: impl Fn(&VignettingAt) -> f64) -> Vec<f64> {
    let mut values: Vec<f64> = entries.iter().map(of).collect();
    values.sort_by(f64::total_cmp);
    values.dedup();
    values
}

/// The vignetting of `entries` (all of one focal length and one aperture) at distance
/// `distance`, by the inverse of the distance.
fn vignetting_at_distance(entries: &[VignettingAt], distance: f64) -> Option<[f64; 3]> {
    let inverses: Vec<f64> = {
        let mut inverses: Vec<f64> = entries.iter().map(|entry| 1.0 / entry.distance).collect();
        inverses.sort_by(f64::total_cmp);
        inverses.dedup();
        inverses
    };
    let (before, after, t) = bracket(&inverses, 1.0 / distance.max(1e-3))?;
    let at = |inverse: f64| {
        entries
            .iter()
            .find(|entry| (1.0 / entry.distance - inverse).abs() < 1e-12)
            .map(|entry| entry.model.k)
    };
    Some(mix(at(inverses[before])?, at(inverses[after])?, t))
}

/// The vignetting of `entries` (all of one focal length) at `aperture` and `distance`, by the
/// stops of the aperture.
fn vignetting_at_aperture(
    entries: &[VignettingAt],
    aperture: f64,
    distance: f64,
) -> Option<[f64; 3]> {
    let apertures = distinct(entries, |entry| entry.aperture);
    let stops: Vec<f64> = apertures.iter().map(|aperture| aperture.log2()).collect();
    let (before, after, t) = bracket(&stops, aperture.max(0.1).log2())?;
    let at = |aperture: f64| -> Option<[f64; 3]> {
        let of: Vec<VignettingAt> = entries
            .iter()
            .filter(|entry| entry.aperture.total_cmp(&aperture).is_eq())
            .copied()
            .collect();
        vignetting_at_distance(&of, distance)
    };
    Some(mix(at(apertures[before])?, at(apertures[after])?, t))
}

/// The vignetting of `lens` at focal length `focal`, aperture `aperture` (an f-number) and
/// distance `distance` (metres); where the aperture or the distance is not known, the widest
/// aperture measured and the farthest distance.
#[must_use]
pub fn vignetting_at(
    lens: &Lens,
    focal: f64,
    aperture: Option<f64>,
    distance: Option<f64>,
) -> Option<Vignetting> {
    let entries = &lens.vignetting;
    let focals = distinct(entries, |entry| entry.focal);
    let (before, after, t) = bracket(&focals, focal)?;
    let aperture = aperture.unwrap_or(0.1);
    let distance = distance.unwrap_or(1e9);
    let at = |focal: f64| -> Option<[f64; 3]> {
        let of: Vec<VignettingAt> = entries
            .iter()
            .filter(|entry| entry.focal.total_cmp(&focal).is_eq())
            .copied()
            .collect();
        vignetting_at_aperture(&of, aperture, distance)
    };
    Some(Vignetting {
        k: mix(at(focals[before])?, at(focals[after])?, t),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATABASE: &str = r#"<!DOCTYPE lensdatabase SYSTEM "lensfun-database.dtd">
<lensdatabase version="2">
    <mount>
        <name>Canon EF</name>
        <compat>M42</compat>
    </mount>
    <camera>
        <maker>Canon</maker>
        <model>Canon EOS 5D Mark IV</model>
        <model lang="en">EOS 5D Mark IV</model>
        <mount>Canon EF</mount>
        <cropfactor>1.0</cropfactor>
    </camera>
    <camera>
        <maker>Nikon Corporation</maker>
        <maker lang="en">Nikon</maker>
        <model>Nikon D850</model>
        <mount>Nikon F AF</mount>
        <cropfactor>1</cropfactor>
    </camera>
    <camera>
        <maker>Canon</maker>
        <model>Canon PowerShot G3</model>
        <mount>canonG3</mount>
        <cropfactor>4.843</cropfactor>
    </camera>
    <lens>
        <maker>Canon</maker>
        <model>Canon EF 24-105mm f/4L IS USM</model>
        <mount>Canon EF</mount>
        <cropfactor>1</cropfactor>
        <calibration>
            <!-- measured -->
            <distortion model="ptlens" focal="24" a="0.01" b="-0.04" c="0"/>
            <distortion model="ptlens" focal="105" a="0.03" b="0" c="0"/>
            <tca model="poly3" focal="24" vr="1.0002" vb="0.9998"/>
            <vignetting model="pa" focal="24" aperture="4" distance="10" k1="-0.4" k2="0" k3="0"/>
            <vignetting model="pa" focal="24" aperture="4" distance="1000" k1="-0.2" k2="0" k3="0"/>
            <vignetting model="pa" focal="24" aperture="8" distance="10" k1="-0.2" k2="0" k3="0"/>
            <vignetting model="pa" focal="24" aperture="8" distance="1000" k1="-0.1" k2="0" k3="0"/>
            <vignetting model="pa" focal="105" aperture="4" distance="10" k1="-0.6" k2="0" k3="0"/>
            <vignetting model="pa" focal="105" aperture="4" distance="1000" k1="-0.6" k2="0" k3="0"/>
        </calibration>
    </lens>
    <lens>
        <maker>Canon</maker>
        <model>Canon EF 24-70mm f/2.8L USM</model>
        <mount>Canon EF</mount>
        <cropfactor>1.6</cropfactor>
        <aspect-ratio>4:3</aspect-ratio>
        <calibration>
            <distortion model="poly3" focal="24" k1="-0.02"/>
            <distortion model="poly5" focal="70" k1="0.01" k2="0.002"/>
            <tca model="linear" focal="50" kr="1.0003" kb="0.9996"/>
        </calibration>
    </lens>
    <lens>
        <maker>Canon</maker>
        <model>Canon PowerShot G3 &amp; compatibles (Standard)</model>
        <model lang="en">fixed lens</model>
        <mount>canonG3</mount>
        <cropfactor>4.843</cropfactor>
        <aspect-ratio>1.333</aspect-ratio>
        <calibration>
            <distortion model="ptlens" focal="7.188" a="0.01839" b="-0.04535" c="0"/>
            <distortion model="acm" focal="10" k1="0.1"/>
        </calibration>
    </lens>
</lensdatabase>
"#;

    fn database() -> Database {
        let mut database = Database::default();
        database.add_xml(DATABASE);
        database
    }

    #[test]
    fn a_database_is_read_with_its_dtd_its_comments_and_its_names_in_languages() {
        let database = database();
        assert_eq!((database.files, database.refused), (1, 0));
        assert_eq!(database.mounts.len(), 1);
        assert_eq!(database.mounts[0].compat, ["M42".to_owned()]);
        assert_eq!(database.cameras.len(), 3);
        assert_eq!(database.lenses.len(), 3);
        let nikon = &database.cameras[1];
        assert_eq!(nikon.makers, ["Nikon Corporation".to_owned()]);
        let zoom = &database.lenses[0];
        assert_eq!(zoom.distortion.len(), 2);
        assert_eq!(zoom.tca.len(), 1);
        assert_eq!(zoom.vignetting.len(), 6);
        assert!((zoom.aspect - 1.5).abs() < 1e-12);
        assert_eq!(zoom.crop_factor, Some(1.0));
        assert_eq!(
            zoom.tca[0].1,
            Tca::Poly3 {
                red: [1.0002, 0.0, 0.0],
                blue: [0.9998, 0.0, 0.0]
            }
        );
    }

    #[test]
    fn aspect_ratios_are_read_as_ratios_and_as_numbers_and_an_unknown_model_is_passed_over() {
        let database = database();
        assert!((database.lenses[1].aspect - 4.0 / 3.0).abs() < 1e-12);
        assert!((database.lenses[2].aspect - 1.333).abs() < 1e-12);
        // Its `acm` distortion is passed over; the `ptlens` is kept.
        assert_eq!(database.lenses[2].distortion.len(), 1);
        assert_eq!(database.lenses[2].models.len(), 2);
    }

    #[test]
    fn what_is_not_a_database_is_counted_and_passed_over() {
        let mut database = Database::default();
        database.add_xml("not xml at all <");
        database.add_xml("<other/>");
        assert_eq!((database.files, database.refused), (0, 2));
        // So is one that nests deeper than the stack goes, and one that declares entities,
        // though the root of either is that of a database.
        let deep = "<lens>".repeat(10_000);
        database.add_xml(&format!("<lensdatabase>{deep}"));
        database.add_xml("<!DOCTYPE lensdatabase [<!ENTITY a \"b\">]><lensdatabase/>");
        assert_eq!((database.files, database.refused), (0, 4));
        assert!(database.is_empty());
    }

    #[test]
    fn a_lens_measured_on_two_crop_factors_is_two_and_is_named_by_the_nearest() {
        let mut database = database();
        database.add_xml(
            r#"<lensdatabase version="2"><lens><maker>Canon</maker>
            <model>Canon EF 24-70mm f/2.8L USM</model><mount>Canon EF</mount>
            <cropfactor>1</cropfactor></lens></lensdatabase>"#,
        );
        assert_eq!(database.lenses.len(), 4);
        let model = "Canon EF 24-70mm f/2.8L USM";
        let full = database.named("canon", model, Some(1.0)).expect("named");
        assert_eq!(full.crop_factor, Some(1.0));
        let crop = database.named("Canon", model, Some(1.5)).expect("named");
        assert_eq!(crop.crop_factor, Some(1.6));
        assert_eq!(database.named("Canon", "Canon EF 50mm f/1.8", None), None);
    }

    #[test]
    fn a_later_file_says_again_what_an_earlier_one_said_of_a_lens() {
        let mut database = database();
        database.add_xml(
            r#"<lensdatabase version="2"><lens><maker>Canon</maker>
            <model>Canon EF 24-70mm f/2.8L USM</model><mount>Canon EF</mount>
            <cropfactor>1.6</cropfactor></lens></lensdatabase>"#,
        );
        assert_eq!(database.lenses.len(), 3);
        let last = database.lenses.last().expect("a lens");
        assert_eq!(last.model, "Canon EF 24-70mm f/2.8L USM");
        // Said again without its calibrations.
        assert_eq!(last.distortion.len(), 0);
    }

    #[test]
    fn a_camera_is_found_by_its_names_as_the_exif_writes_them() {
        let database = database();
        let found = database
            .camera("NIKON CORPORATION", "NIKON D850")
            .expect("found");
        assert_eq!(found.mount, "Nikon F AF");
        let found = database
            .camera("Canon", "Canon  EOS 5D Mark IV")
            .expect("found");
        assert!((found.crop_factor - 1.0).abs() < 1e-12);
        assert_eq!(database.camera("Canon", "Canon EOS R5"), None);
    }

    #[test]
    fn the_words_of_a_name_part_letters_from_digits() {
        assert_eq!(
            words("EF24-105mm f/4L IS USM"),
            ["ef", "24", "105", "mm", "f", "4", "l", "is", "usm"]
        );
        assert_eq!(words("f/2.8"), ["f", "2.8"]);
        assert_eq!(words("1.4x."), ["1.4", "x"]);
        assert_eq!(words("24.0-70.0 mm f/2.80"), ["24", "70", "mm", "f", "2.8"]);
    }

    #[test]
    fn a_lens_is_matched_by_its_words_and_never_by_other_numbers() {
        let database = database();
        let camera = database.camera("Canon", "Canon EOS 5D Mark IV");
        let found = database.matches(camera, Some("EF24-105mm f/4L IS USM"));
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.model, "Canon EF 24-105mm f/4L IS USM");
        assert!((found[0].1 - 1.0).abs() < 1e-12);
        let none = database.matches(camera, Some("EF 70-200mm f/2.8L IS USM"));
        assert_eq!(none.len(), 0);
    }

    #[test]
    fn a_lens_of_another_mount_is_not_matched_where_the_camera_is_known() {
        let database = database();
        let nikon = database.camera("NIKON CORPORATION", "NIKON D850");
        assert_eq!(
            database
                .matches(nikon, Some("EF24-105mm f/4L IS USM"))
                .len(),
            0
        );
        // Where the camera is not known, any mount counts.
        assert_eq!(
            database.matches(None, Some("EF24-105mm f/4L IS USM")).len(),
            1
        );
    }

    #[test]
    fn a_camera_with_a_lens_of_its_own_finds_it_by_its_mount() {
        let database = database();
        let g3 = database.camera("Canon", "Canon PowerShot G3");
        let found = database.matches(g3, None);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0.mounts, ["canonG3".to_owned()]);
    }

    #[test]
    fn distortion_is_interpolated_linearly_between_the_focal_lengths_measured() {
        let database = database();
        let zoom = &database.lenses[0];
        // 64.5 is half way from 24 to 105.
        let half = distortion_at(zoom, 64.5).expect("measured");
        assert!(half.same_kind(zoom.distortion[0].1));
        let terms = half.terms();
        assert!(
            (terms[0] - 0.02).abs() < 1e-12 && (terms[1] + 0.02).abs() < 1e-12,
            "{terms:?}"
        );
        // Beyond them, the nearest.
        assert_eq!(distortion_at(zoom, 10.0), Some(zoom.distortion[0].1));
        assert_eq!(distortion_at(zoom, 200.0), Some(zoom.distortion[1].1));
        // Between models of two kinds, the nearer.
        let short = &database.lenses[1];
        assert_eq!(distortion_at(short, 30.0), Some(short.distortion[0].1));
        assert_eq!(distortion_at(short, 60.0), Some(short.distortion[1].1));
    }

    #[test]
    fn vignetting_is_interpolated_in_focal_length_stops_and_inverse_distance() {
        let database = database();
        let zoom = &database.lenses[0];
        let k1 = |focal: f64, aperture: Option<f64>, distance: Option<f64>| {
            vignetting_at(zoom, focal, aperture, distance)
                .expect("measured")
                .k[0]
        };
        // As measured.
        assert!((k1(24.0, Some(4.0), Some(10.0)) + 0.4).abs() < 1e-12);
        // f/5.657 is half way from f/4 to f/8 in stops.
        assert!((k1(24.0, Some(4.0 * 2_f64.sqrt()), Some(10.0)) + 0.3).abs() < 1e-9);
        // Half way from 10 m to 1000 m by the inverse of the distance: about 19.8 m.
        let half = 2.0 / (0.1 + 0.001);
        assert!((k1(24.0, Some(4.0), Some(half)) + 0.3).abs() < 1e-9);
        // Half way from 24 to 105 mm at f/4, far away: (-0.2 + -0.6) / 2.
        assert!((k1(64.5, Some(4.0), None) + 0.4).abs() < 1e-9);
        // Not known: the widest aperture and the farthest distance.
        assert!((k1(24.0, None, None) + 0.2).abs() < 1e-12);
    }

    #[test]
    fn tca_of_one_focal_length_is_that_at_every_focal_length() {
        let database = database();
        let short = &database.lenses[1];
        assert_eq!(tca_at(short, 24.0), Some(short.tca[0].1));
        assert_eq!(tca_at(short, 70.0), Some(short.tca[0].1));
        assert_eq!(tca_at(&database.lenses[2], 7.0), None);
    }
}

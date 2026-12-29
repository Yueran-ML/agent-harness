//! `timeline.export` and `timeline.import`: a timeline of the project written as the files that
//! other editors exchange, and one read from them (`clavilux_interchange`).
//!
//! `timeline.export` changes nothing: the timeline as the project has it now is written as
//! OTIO, as FCPXML, as the EDL of one track of picture (with the CDLs of its clips, where they
//! are asked for), as the EDL of its markers or a list of them in CSV, or as the CDLs of the
//! clips of a track alone, in a `.cdl` or a `.ccc`. The text is answered, or written to the
//! file that is named (whole, and never over the project's media or proxies), with what the
//! file does not carry. The CDL of a clip is that of the Primaries of its first corrector
//! (`cdl::from_grade`), in the working space that the engine grades in: the luma of the
//! project's timeline space and its "Use S-curve for contrast".
//!
//! `timeline.import` adds a timeline, and the files that it is cut from that the project has
//! not, in one transaction, which is one step to undo: the file is read, the media that the
//! project has is found (`to_model::wanted`), the files that it has not are read as
//! `media.inspect` reads them, each alone, so that one that is not there leaves its clips
//! out and not the whole import, and the operations are made of the project as it then is
//! (`to_model::import`), while it is locked. It answers as `transaction.apply` does, with
//! what was not carried and what the project cannot hold beside it; and, of an EDL, with the
//! CDL that it says of each clip, which `"cdl": "apply"` puts as the first node of the grade
//! of the clip in the same transaction. With `"dry": true` it reads the file alone and changes
//! nothing: it answers the name of the timeline, the files that an import would read as media,
//! and what the file does not carry, so that a client that may not read every file can ask
//! before the engine does.
//!
//! With `luts`, `timeline.export` also bakes the grade of each graded clip that it writes
//! into a cube of 33 points, as `grade.export_lut` does (`crate::lut_export`), in the folder
//! that is named: what a CDL cannot say of a grade goes to another editor so (plan Q22).
//!
//! FCPXML writes a clip of a multicam clip as one (`from_model::Nesting::Multicam`), with the
//! multicam clip among its resources, unless `flatten` asks for it to be laid flat as every
//! other format lays it; an FCPXML with multicam clips is imported with one multicam clip of
//! the project for each (`$multicam1`, …), before the timeline, in the same transaction.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use clavilux_interchange::cdl::{self, Cdl, Fit, Working};
use clavilux_interchange::edl::{self, CdlForm};
use clavilux_interchange::from_model::Nesting;
use clavilux_interchange::ir::{Note, NoteKind, Place, Timeline};
use clavilux_interchange::to_model::{self, Beside, Candidate, Inspected};
use clavilux_interchange::{fcpxml, from_model, otio};
use clavilux_model::grade::Target;
use clavilux_model::keyframes::KeyClock;
use clavilux_model::{xml, Change, Media, Project, Rate};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::{
    cannot_read, read, tell_when_due, wait_for, Connection, Engine, Kind, Reply, WorkedOutError,
};
use crate::grading::LutPlaces;
use crate::rpc::{self, Fault};

/// What `timeline.export` takes.
const EXPORT_TAKES: &str = r#"{"timeline":"t1","format":"otio"|"edl"|"fcpxml"|"marker_edl"|"marker_csv"|"cdl"|"ccc","track"?:"V1","cdl"?:"comments"|"reference","path"?:"<file>","replace"?:false,"luts"?:{"folder":"<folder>","replace"?:false},"flatten"?:false}"#;

/// What `timeline.import` takes.
const IMPORT_TAKES: &str = r#"{"path":"<file>","format"?:"otio"|"otioz"|"edl"|"fcpxml","rate"?:{"num":25,"den":1},"start"?:90000,"name"?:"Reel 2","revision"?:12,"cdl"?:"apply","dry"?:false,"approved_offline"?:[]}"#;

/// What a timeline is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Otio,
    Edl,
    Fcpxml,
    MarkerEdl,
    /// The markers of the timeline and of its clips, as a list of CSV.
    MarkerCsv,
    Cdl,
    Ccc,
}

/// How the CDL of a clip is written with its event of an EDL.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Form {
    Comments,
    Reference,
}

/// The params of `timeline.export`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Export {
    timeline: String,
    format: Format,
    /// The track of picture of an EDL or of CDLs: the first, where none is named.
    #[serde(default)]
    track: Option<String>,
    /// How the CDLs of the clips are written in an EDL: not at all, where it is left out.
    #[serde(default)]
    cdl: Option<Form>,
    /// The file to write: the text is answered, where it is left out.
    #[serde(default)]
    path: Option<String>,
    /// Whether a file that is there is written over.
    #[serde(default)]
    replace: bool,
    /// Where the grade of each graded clip is baked as a LUT: not at all, where it is left
    /// out.
    #[serde(default)]
    luts: Option<Luts>,
    /// Whether FCPXML lays the clips of multicam clips flat, as every other format does: it
    /// writes them as multicam clips, where it is left out.
    #[serde(default)]
    flatten: bool,
}

/// Where the LUTs of the clips of an export are written.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Luts {
    /// The folder, which is there.
    folder: String,
    /// Whether a LUT that is there is written over: the `replace` of the export is of the file
    /// of the timeline alone.
    #[serde(default)]
    replace: bool,
}

/// What is done with the CDLs that a file says of its clips.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum CdlUse {
    /// Each is put as the first node of the grade of its clip.
    Apply,
}

/// What a file is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Otio,
    /// An `.otioz`: the archive that holds an `.otio` and its media.
    Otioz,
    Edl,
    Fcpxml,
}

/// The params of `timeline.import`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Import {
    path: String,
    /// What the file is: what its name ends with says, where it is left out.
    #[serde(default)]
    format: Option<Source>,
    /// The rate that an EDL is counted at, which it does not say: that of the first timeline
    /// of the project, or 24 frames a second, where it is left out.
    #[serde(default)]
    rate: Option<Rate>,
    /// The number of the first frame of the timeline of an EDL: its first record, where it is
    /// left out.
    #[serde(default)]
    start: Option<i64>,
    /// The name that the timeline is given: that which the file says, where it is left out.
    #[serde(default)]
    name: Option<String>,
    /// The revision that the project is to be at, as `transaction.apply` takes one.
    #[serde(default)]
    revision: Option<u64>,
    /// What is done with the CDLs that an EDL says: they are answered alone, where it is
    /// left out.
    #[serde(default)]
    cdl: Option<CdlUse>,
    /// Whether only the file is read, and what it would bring answered: nothing of the
    /// project changes, and no media is read.
    #[serde(default)]
    dry: bool,
    /// If supplied, refuse before applying any edit unless these are exactly the
    /// missing media the caller has accepted. Omission keeps the original API.
    #[serde(default)]
    approved_offline: Option<Vec<Value>>,
}

/// The answer to `timeline.import`: that of `transaction.apply`, and what the import tells.
#[derive(Serialize)]
struct Imported<'a> {
    revision: u64,
    done: &'a RawValue,
    next_id: u64,
    names: &'a BTreeMap<String, String>,
    clamped: &'a [usize],
    /// The id of the timeline that was added.
    timeline: Option<&'a str>,
    /// What was not carried: by the file, and by the import into the project.
    notes: Vec<Value>,
    /// What the project cannot hold: the media whose files are not there, and the clips that
    /// were left out.
    beside: Value,
    /// The CDL that the file says of each clip that was put, by the id of the clip, and
    /// whether it was put as a node.
    cdls: Vec<Value>,
    /// The id that the file names the CDL of a clip by, in a collection beside it.
    cdl_references: Vec<Value>,
}

/// What a file says: its timeline, and, of an EDL, the CDL of each clip and the id that it
/// names one by, by the ids of the clips.
struct Said {
    timeline: Timeline,
    cdls: BTreeMap<String, Cdl>,
    references: BTreeMap<String, String>,
}

/// What an import tells beside its operations.
#[derive(Default)]
struct Told {
    notes: Vec<Note>,
    beside: Beside,
    /// The name in the transaction of each clip that was put, by its id in the file.
    clips: BTreeMap<String, String>,
}

/// A path that a client names: absolute, or refused.
fn absolute(path: &str) -> Result<PathBuf, Fault> {
    let path = PathBuf::from(path);
    if path.is_absolute() {
        Ok(path)
    } else {
        Err(
            Fault::params(format!("the path {} is not absolute", path.display()))
                .with_data(json!({"reason": "relative", "path": path})),
        )
    }
}

/// Where the path of a file leads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Reach {
    /// To this computer: a drive, a drive letter that is mapped to a share among them, or a
    /// path of a system without drives.
    Here,
    /// To a share of another computer, `host/share` in lowercase: `\\host\share\…`,
    /// `//host/share/…` or `\\?\UNC\host\share\…`.
    Share(String),
    /// Elsewhere, through the namespaces of devices (`\\?\GLOBALROOT\…`, `\\.\pipe\…`), or to a
    /// host that names no share.
    Elsewhere,
}

/// Where `path` leads, with either slash.
pub(crate) fn reach(path: &str) -> Reach {
    let path = path.replace('\\', "/");
    let Some(rest) = path.strip_prefix("//") else {
        return Reach::Here;
    };
    let rest = match rest.strip_prefix("?/").or_else(|| rest.strip_prefix("./")) {
        Some(inner) => {
            let bytes = inner.as_bytes();
            let drive = bytes.len() >= 2
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && bytes.get(2).is_none_or(|after| *after == b'/');
            if drive {
                return Reach::Here;
            }
            match inner.get(..4) {
                Some(unc) if unc.eq_ignore_ascii_case("UNC/") => &inner[4..],
                _ => return Reach::Elsewhere,
            }
        }
        None => rest,
    };
    let mut parts = rest.split('/');
    match (parts.next(), parts.next()) {
        (Some(host), Some(share)) if !host.is_empty() && !share.is_empty() => {
            Reach::Share(format!("{}/{}", host.to_lowercase(), share.to_lowercase()))
        }
        _ => Reach::Elsewhere,
    }
}

/// The shares of other computers that media of the project lies on.
fn shares_of(project: &[Candidate]) -> BTreeSet<String> {
    project
        .iter()
        .filter_map(|candidate| match reach(&candidate.media.path) {
            Reach::Share(share) => Some(share),
            Reach::Here | Reach::Elsewhere => None,
        })
        .collect()
}

/// The files of `inspect` that an import reads, and those that it does not open because they
/// lie on another computer: each on a share that no media of the project lies on (`shares`),
/// or elsewhere than on a share. Opening one would have Windows sign in to that computer with
/// the user's name, for a file that the user named only by the timeline.
fn near_and_far(inspect: Vec<String>, shares: &BTreeSet<String>) -> (Vec<String>, Vec<String>) {
    inspect.into_iter().partition(|path| match reach(path) {
        Reach::Here => true,
        Reach::Share(share) => shares.contains(&share),
        Reach::Elsewhere => false,
    })
}

/// Why each media of `timeline`, and of its multicam clips, whose file is one of `far` is
/// offline, by its id in the file.
fn far_reasons(timeline: &Timeline, far: &[String]) -> BTreeMap<String, String> {
    let multicams = timeline
        .multicams
        .iter()
        .flat_map(|multicam| &multicam.timeline.media);
    timeline
        .media
        .iter()
        .chain(multicams)
        .filter(|media| to_model::among_files(&media.path, far))
        .map(|media| {
            let why = format!(
                "the file of {} is on another computer ({}), on a share that no media of the \
                 project lies on: it was not opened, and its clips are left out, as gaps",
                media.name, media.path
            );
            (media.id.clone(), why)
        })
        .collect()
}

/// A note as it is answered: its kind, what it is of, and its reason.
fn note_json(note: &Note) -> Value {
    let place = match &note.place {
        Place::Timeline => json!({"timeline": true}),
        Place::Track(track) => json!({"track": track}),
        Place::Item { track, item } => json!({"track": track, "item": item}),
        Place::Media(media) => json!({"media": media}),
    };
    let mut value = json!({"kind": note.kind.name(), "place": place, "reason": note.reason});
    // Preserve the original reason for older clients and interchange diagnostics.
    let codes = [
        ("the clip is not seen, and an EDL", "edl_gap"),
        ("an EDL has no dip", "dip"),
        ("an EDL has one speed", "speed"),
        ("the timecode of the sources is not known", "source_code"),
        ("an EDL holds one track", "edl_track"),
        (
            "the markers of the timeline are not in the EDL",
            "no_markers",
        ),
        ("the keys of its crop are not written", "crop"),
        ("the softness of its crop is not written", "crop_soft"),
        ("the pan of its sound is not written", "pan"),
        ("its speed changes on the way", "speed_linear"),
        ("Final Cut has no clip of a colour", "color_gap"),
        ("Final Cut has no markers of a timeline", "chapter"),
        ("the colours of markers are not written", "marker_color"),
    ];
    if let Some((_, code)) = codes
        .iter()
        .find(|(prefix, _)| note.reason.starts_with(*prefix))
    {
        value["code"] = json!(code);
    }
    value
}

fn notes_json(notes: &[Note]) -> Vec<Value> {
    notes.iter().map(note_json).collect()
}

/// What an import could not put into the project, as it is answered.
fn beside_json(beside: &Beside) -> Value {
    let offline: Vec<Value> = beside
        .offline
        .iter()
        .map(|media| {
            json!({
                "id": media.id, "name": media.name, "path": media.path, "reel": media.reel,
            })
        })
        .collect();
    let left_out: Vec<Value> = beside
        .left_out
        .iter()
        .map(|left| {
            json!({
                "track": left.track, "at": left.at, "length": left.clip.length,
                "clip": left.clip.id, "name": left.clip.name,
            })
        })
        .collect();
    json!({"offline": offline, "left_out": left_out})
}

/// The working space that the grades of `project` are made in, as a CDL is made of them.
fn working(project: &Project) -> Result<Working, Fault> {
    let luma = crate::managed::grade_luma(&project.color)
        .map_err(|message| Fault::new(rpc::CANNOT_READ, message))?;
    Ok(Working {
        luma: luma.map(f64::from),
        s_curve_contrast: project.color.s_curve_contrast,
    })
}

/// The CDL of each clip of the track `track` of the timeline `timeline` of `project`, by the
/// id of the clip: of the Primaries of its first corrector, at the first frame of the clip.
/// With them, what the CDL of a clip does not say of its grade.
#[allow(
    clippy::cast_precision_loss,
    reason = "a frame within 2^53, as the project keeps every whole number"
)]
fn cdls_of(
    project: &Project,
    timeline: &str,
    track: &str,
    exported: &Timeline,
) -> Result<(BTreeMap<String, Cdl>, Vec<Note>), Fault> {
    let working = working(project)?;
    let mut cdls = BTreeMap::new();
    let mut notes = vec![];
    let found = project.timelines.iter().find(|t| t.id == timeline);
    let clips = found.into_iter().flat_map(|timeline| {
        let of_track = timeline.tracks.iter().filter(move |t| t.id == track);
        of_track.flat_map(move |track| track.clips.iter().map(move |clip| (timeline, clip)))
    });
    for (timeline, clip) in clips {
        let frame = KeyClock::of(clip, project, timeline.rate).at(clip.start);
        let graded = cdl::from_grade(&clip.grade, frame as f64, &working);
        let place = Place::Item {
            track: track.to_owned(),
            item: clip.id.clone(),
        };
        if let Fit::Fitted { max_error, .. } = &graded.fit {
            notes.push(Note {
                kind: NoteKind::Grade,
                place: place.clone(),
                reason: format!(
                    "its Primaries are not a CDL exactly: the CDL is the nearest to them, \
                     within {max_error:.4} of them on any channel"
                ),
            });
        }
        if !graded.beyond.is_empty() {
            notes.push(Note {
                kind: NoteKind::Grade,
                place,
                reason: "its grade has more than the Primaries of its first corrector, which \
                         is all that a CDL says"
                    .to_owned(),
            });
        }
        cdls.insert(clip.id.clone(), graded.cdl);
        if clip.nested().is_some() {
            let prefix = format!("{}.", clip.id);
            let mut inherited = 0;
            for item in exported
                .tracks
                .iter()
                .filter(|lane| lane.id == track)
                .flat_map(|lane| &lane.items)
            {
                if let clavilux_interchange::ir::Item::Clip(piece) = item {
                    if piece.id.starts_with(&prefix) {
                        cdls.insert(piece.id.clone(), graded.cdl);
                        inherited += 1;
                    }
                }
            }
            notes.push(Note {
                kind: NoteKind::Grade,
                place: Place::Item { track: track.to_owned(), item: clip.id.clone() },
                reason: if inherited == 0 {
                    "No flattened item could inherit the outer clip CDL.".into()
                } else {
                    "The flattened items use the outer clip CDL. Inner grades are not combined with it.".into()
                },
            });
        }
    }
    Ok((cdls, notes))
}

/// A LUT that an export bakes: the track and the clip whose grade it is, its file, and the
/// name of its file.
struct Cube<'a> {
    track: &'a str,
    clip: &'a str,
    file: PathBuf,
    name: String,
}

/// The most names of LUTs that are there that a refusal says in its message: its data names
/// every one.
const NAMED_IN_MESSAGE: usize = 8;

/// Refuse with `luts_exist`, naming every one, where one of `cubes` is there. One that cannot
/// be looked at is taken to be there: nothing is written over unasked.
fn none_there(cubes: &[Cube<'_>]) -> Result<(), Fault> {
    let there: Vec<&Cube<'_>> = cubes
        .iter()
        .filter(|cube| !matches!(cube.file.try_exists(), Ok(false)))
        .collect();
    if there.is_empty() {
        return Ok(());
    }
    let mut shown: Vec<&str> = there
        .iter()
        .take(NAMED_IN_MESSAGE)
        .map(|cube| cube.name.as_str())
        .collect();
    if there.len() > NAMED_IN_MESSAGE {
        shown.push("…");
    }
    let message = format!(
        "{} of the {} LUTs of this export are there already ({}): ask with luts.replace to \
         replace them",
        there.len(),
        cubes.len(),
        shown.join(", ")
    );
    let files: Vec<&Path> = there.iter().map(|cube| cube.file.as_path()).collect();
    Err(Fault::new(rpc::REFUSED, message)
        .with_data(json!({"reason": "luts_exist", "files": files, "of": cubes.len()})))
}

/// Bake the grade of each graded clip of the timeline that `asked` names into a cube of 33
/// points in `folder`, named by the timeline and the clip (`Cut.c7.cube`), and by a number
/// where another has that name (`Cut.a_b-2.cube`): of the track of an EDL or of CDLs, and else
/// of every track of picture. The names keep the letters of every script, as the films of an
/// export of each clip are named (`render::safe_name`). Each is baked as `grade.export_lut`
/// bakes the grade of a clip, at its first frame. What was written, and a note for each: one
/// that cannot be baked is noted with why, and the others are written.
///
/// A LUT that is there is replaced only where `luts.replace` asks for it: the `replace` of the
/// export is of the file of the timeline alone. Where one is there and may not be replaced,
/// nothing is written, and the refusal (`luts_exist`) names every one that is there, so that a
/// client can ask once before it asks again with `luts.replace`.
fn luts_of(
    project: &Project,
    dir: &Path,
    places: &LutPlaces,
    asked: &Export,
    folder: &Path,
) -> Result<(Vec<Value>, Vec<Note>), Fault> {
    if !folder.is_dir() {
        return Err(
            Fault::params(format!("{} is not a folder", folder.display()))
                .with_data(json!({"reason": "not_a_folder", "path": folder})),
        );
    }
    let mut written = vec![];
    let mut notes = vec![];
    let Some(timeline) = project.timelines.iter().find(|t| t.id == asked.timeline) else {
        return Ok((written, notes));
    };
    let one = matches!(asked.format, Format::Edl | Format::Cdl | Format::Ccc);
    let pictures = timeline
        .tracks
        .iter()
        .filter(|track| track.kind == clavilux_model::TrackKind::Video);
    let named = asked.track.as_deref();
    let tracks: Vec<_> = pictures
        .filter(|track| named.is_none_or(|named| track.id == named))
        .take(if one || named.is_some() {
            1
        } else {
            usize::MAX
        })
        .collect();
    // The names that are given, in lower case, as one that differs in case alone is the same
    // file on Windows and on macOS.
    let mut given = BTreeSet::new();
    let mut cubes = vec![];
    for track in tracks {
        for clip in track.clips.iter().filter(|clip| !clip.grade.is_empty()) {
            let stem = format!(
                "{}.{}",
                crate::render::safe_name(&timeline.name),
                crate::render::safe_name(&clip.id)
            );
            let mut name = format!("{stem}.cube");
            let mut number = 2;
            while !given.insert(name.to_lowercase()) {
                name = format!("{stem}-{number}.cube");
                number += 1;
            }
            cubes.push(Cube {
                track: &track.id,
                clip: &clip.id,
                file: folder.join(&name),
                name,
            });
        }
    }
    let replace = asked.luts.as_ref().is_some_and(|luts| luts.replace);
    if !replace {
        none_there(&cubes)?;
    }
    for cube in cubes {
        let place = Place::Item {
            track: cube.track.to_owned(),
            item: cube.clip.to_owned(),
        };
        let baked = cube
            .file
            .to_str()
            .ok_or_else(|| "its path is not text".to_owned());
        let baked = baked.and_then(|path| {
            let request = crate::lut_export::Request {
                grade: Target::Clip {
                    timeline: timeline.id.clone(),
                    clip: cube.clip.to_owned(),
                },
                node: None,
                size: 33,
                path: path.to_owned(),
                frame: None,
                replace,
            };
            crate::lut_export::export(project, dir, places, &request).map_err(|fault| fault.message)
        });
        let reason = match baked {
            Ok(_) => {
                written.push(json!({"track": cube.track, "clip": cube.clip, "path": cube.file}));
                format!("its grade is written as the LUT {}", cube.name)
            }
            Err(message) => format!("its grade could not be written as a LUT: {message}"),
        };
        notes.push(Note {
            kind: NoteKind::Grade,
            place,
            reason,
        });
    }
    Ok((written, notes))
}

/// A timeline as it was written: the text, what the file does not carry of the timeline, and
/// what the project has that is not exchanged at all.
struct Written {
    text: String,
    notes: Vec<Note>,
    beyond: Vec<Note>,
}

/// The timeline that `asked` names, of `project`, written as `asked` says.
fn written(project: &Project, asked: &Export) -> Result<Written, Fault> {
    let refused = |reason: &str, message: String| {
        Fault::params(message).with_data(json!({"reason": reason, "timeline": asked.timeline}))
    };
    // FCPXML alone has multicam clips.
    let nesting = if asked.format == Format::Fcpxml && !asked.flatten {
        Nesting::Multicam
    } else {
        Nesting::Flatten
    };
    let timeline = from_model::timeline_with(project, &asked.timeline, nesting)
        .map_err(|error| refused("timeline", error.to_string()))?;
    // The track of an EDL, and of CDLs: the one that is named, or the first of picture.
    let track = || {
        let first = timeline
            .tracks
            .iter()
            .find(|track| track.kind == clavilux_interchange::ir::TrackKind::Video);
        asked
            .track
            .clone()
            .or_else(|| first.map(|track| track.id.clone()))
            .ok_or_else(|| refused("track", "the timeline has no track of picture".to_owned()))
    };
    let of_edl = |error: edl::EdlError| refused("edl", error.to_string());
    let (text, mut notes) = match asked.format {
        Format::Otio => {
            let exported = otio::export(&timeline);
            (exported.text, exported.notes)
        }
        Format::Fcpxml => {
            let exported = fcpxml::export(&timeline);
            (exported.text, exported.notes)
        }
        Format::MarkerEdl => {
            let exported = edl::export_markers(&timeline).map_err(of_edl)?;
            (exported.text, exported.notes)
        }
        Format::MarkerCsv => {
            let exported = edl::export_marker_csv(&timeline).map_err(of_edl)?;
            (exported.text, exported.notes)
        }
        Format::Edl => {
            let track = track()?;
            match asked.cdl {
                None => {
                    let exported = edl::export(&timeline, &track).map_err(of_edl)?;
                    (exported.text, exported.notes)
                }
                Some(form) => {
                    let (cdls, told) = cdls_of(project, &asked.timeline, &track, &timeline)?;
                    let form = match form {
                        Form::Comments => CdlForm::Comments,
                        Form::Reference => CdlForm::Reference,
                    };
                    let graded =
                        edl::export_graded(&timeline, &track, &cdls, form).map_err(of_edl)?;
                    let mut notes = graded.edl.notes;
                    notes.extend(told);
                    (graded.edl.text, notes)
                }
            }
        }
        Format::Cdl | Format::Ccc => {
            // The CDLs of the events of the EDL of the track, by the ids that the EDL names
            // them by.
            let track = track()?;
            let (cdls, told) = cdls_of(project, &asked.timeline, &track, &timeline)?;
            let graded =
                edl::export_graded(&timeline, &track, &cdls, CdlForm::Reference).map_err(of_edl)?;
            let text = if asked.format == Format::Ccc {
                cdl::write_ccc(&graded.corrections)
            } else {
                cdl::write_cdl(&graded.corrections)
            };
            (text, told)
        }
    };
    // What the project has beyond what is exchanged is told apart from what this file lacks.
    let beyond = timeline.notes;
    notes.retain(|note| !beyond.contains(note));
    Ok(Written {
        text,
        notes,
        beyond,
    })
}

/// The refusal of a file to write that is there, and is not to be replaced.
fn is_there(path: &Path) -> Fault {
    Fault::new(rpc::REFUSED, format!("{} is there", path.display()))
        .with_data(json!({"reason": "exists", "path": path}))
}

/// `timeline.export`.
async fn export(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Export = rpc::params("timeline.export", EXPORT_TAKES, params)?;
    let path = asked.path.as_deref().map(absolute).transpose()?;
    let folder = asked.luts.as_ref().map(|luts| absolute(&luts.folder));
    let folder = folder.transpose()?;
    let project = engine.state.lock().await.history.snapshot();
    let places = engine.luts.clone();
    let dir = PathBuf::from(&engine.project);
    // Written, and put where it is asked for, on a thread of its own.
    let made = tokio::task::spawn_blocking(move || {
        let mut written = written(&project, &asked)?;
        // A file that may not be written over is refused before a LUT is written.
        if let Some(path) = &path {
            crate::render::output::not_a_source(path, &project)?;
            if path.exists() && !asked.replace {
                return Err(is_there(path));
            }
        }
        let mut luts = None;
        if let Some(folder) = &folder {
            let (baked, told) = luts_of(&project, &dir, &places, &asked, folder)?;
            written.notes.extend(told);
            luts = Some(baked);
        }
        let mut result = json!({
            "notes": notes_json(&written.notes),
            "beyond": notes_json(&written.beyond),
        });
        if let Some(luts) = luts {
            result["luts"] = json!(luts);
        }
        match path {
            Some(path) => {
                let csv;
                let text = if matches!(asked.format, Format::MarkerCsv) {
                    csv = format!("\u{feff}{}", written.text);
                    csv.as_bytes()
                } else {
                    written.text.as_bytes()
                };
                crate::lut_export::write_whole(&path, text, asked.replace).map_err(|error| {
                    // Made there since it was looked for.
                    if error.kind() == std::io::ErrorKind::AlreadyExists {
                        return is_there(&path);
                    }
                    let message = format!("cannot write {}: {error}", path.display());
                    let data = json!({
                        "reason": "write", "path": path, "message": error.to_string(),
                    });
                    Fault::new(rpc::CANNOT_READ, message).with_data(data)
                })?;
                result["path"] = json!(path);
            }
            None => result["text"] = json!(written.text),
        }
        Ok(result)
    })
    .await
    .map_err(|error| Fault::new(rpc::CANNOT_READ, format!("the engine failed: {error}")))??;
    Ok(match connection.queue(rpc::result_line(id, &made)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

/// What the file at `path` is, by what its name ends with.
fn source_of(path: &Path) -> Option<Source> {
    let ending = path.extension()?.to_str()?.to_ascii_lowercase();
    match ending.as_str() {
        "otio" => Some(Source::Otio),
        "otioz" => Some(Source::Otioz),
        "edl" => Some(Source::Edl),
        "fcpxml" | "fcpxmld" => Some(Source::Fcpxml),
        _ => None,
    }
}

/// The text of the file at `path`, or of the `Info.fcpxml` in it, where it is a folder, as an
/// `.fcpxmld` is. One that is longer than `most` bytes is refused before it is read.
fn text_of(path: &Path, most: u64) -> Result<String, Fault> {
    let file = if path.is_dir() {
        path.join("Info.fcpxml")
    } else {
        path.to_owned()
    };
    let refused = |why: &str| cannot_read(&file.display().to_string(), "read", why);
    let size = std::fs::metadata(&file)
        .map_err(|error| refused(&error.to_string()))?
        .len();
    if size > most {
        let why = format!("{size} bytes is longer than any timeline ({most} at most)");
        return Err(refused(&why));
    }
    let data = std::fs::read(&file).map_err(|error| refused(&error.to_string()))?;
    let encoding =
        || refused("The file has invalid text encoding. Save it as UTF-8 and import again.");
    if data.starts_with(&[0xff, 0xfe]) || data.starts_with(&[0xfe, 0xff]) {
        if data.len() % 2 != 0 {
            return Err(encoding());
        }
        let words: Vec<u16> = data[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|b| {
                if data[0] == 0xff {
                    u16::from_le_bytes([b[0], b[1]])
                } else {
                    u16::from_be_bytes([b[0], b[1]])
                }
            })
            .collect();
        return String::from_utf16(&words).map_err(|_| encoding());
    }
    String::from_utf8(data)
        .map(|s| s.trim_start_matches('\u{feff}').to_owned())
        .map_err(|_| encoding())
}

/// What `text` says, read as `source`: an EDL at `rate`, from `start`, with its CDLs.
fn parsed(text: &str, source: Source, rate: Rate, start: Option<i64>) -> Result<Said, String> {
    let alone = |timeline: Timeline| Said {
        timeline,
        cdls: BTreeMap::new(),
        references: BTreeMap::new(),
    };
    match source {
        Source::Otio | Source::Otioz => otio::import(text)
            .map(alone)
            .map_err(|error| error.to_string()),
        Source::Fcpxml => fcpxml::import(text)
            .map(alone)
            .map_err(|error| error.to_string()),
        Source::Edl => edl::import(text, &edl::Options { rate, start })
            .map(|read| Said {
                timeline: read.timeline,
                cdls: read.cdls,
                references: read.cdl_references,
            })
            .map_err(|error| error.to_string()),
    }
}

/// A CDL as it is answered.
fn cdl_json(cdl: &Cdl) -> Value {
    json!({
        "slope": cdl.slope, "offset": cdl.offset, "power": cdl.power,
        "saturation": cdl.saturation,
    })
}

/// Each of the files at `paths` as media, as `media.inspect` reads one, or none where it is
/// not there or cannot be read. Keep input order even when probes finish out of order.
async fn inspected(
    engine: &Engine,
    connection: &Connection,
    paths: Vec<String>,
) -> Result<Vec<Inspected>, Reply> {
    let total = paths.len();
    let mut files: Vec<_> = paths
        .into_iter()
        .map(|path| Inspected { path, found: None })
        .collect();
    let mut jobs = tokio::task::JoinSet::new();
    let mut next = 0;
    let mut done = 0;
    let mut last = Instant::now();
    loop {
        if done == 0 || done == total || last.elapsed().as_millis() >= 100 {
            connection
                .queue(rpc::notification_line(
                    "timeline.import.progress",
                    &json!({
                        "done": done, "total": total
                    }),
                ))
                .map_err(Reply::Refused)?;
            last = Instant::now();
        }
        while next < total && jobs.len() < super::READ_AT_ONCE {
            let index = next;
            next += 1;
            let file = files[index].path.clone();
            let reading = Arc::clone(&engine.reading);
            let gate = engine.read_gate.clone();
            jobs.spawn(async move {
                if !Path::new(&file).is_absolute() {
                    return (index, None);
                }
                let permit = reading
                    .acquire_owned()
                    .await
                    .expect("the semaphore is never closed");
                let task = tokio::task::spawn_blocking(move || {
                    let _permit = permit;
                    if let Some(gate) = gate {
                        wait_for(&gate);
                    }
                    read(&file).ok()
                });
                (index, task.await.ok().flatten().map(Candidate::of))
            });
        }
        let Some(finished) = jobs.join_next().await else {
            break;
        };
        let (index, found) =
            finished.map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?;
        files[index].found = found;
        done += 1;
    }
    Ok(files)
}

/// `timeline.import`.
#[allow(
    clippy::too_many_lines,
    reason = "the file read, what it wants inspected, and the transaction made of it, in turn"
)]
async fn import(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Import = rpc::params("timeline.import", IMPORT_TAKES, params)?;
    let path = absolute(&asked.path)?;
    let source = asked.format.or_else(|| source_of(&path)).ok_or_else(|| {
        Fault::params(format!(
            "{} is not named as an .otio, an .otioz, an .edl or an .fcpxml is: say its format",
            path.display()
        ))
        .with_data(json!({"reason": "format", "path": path}))
    })?;
    // The media that the project has, and the rate that an EDL is read at where none is given.
    let (candidates, rate) = {
        let state = engine.state.lock().await;
        let project = state.history.project();
        let candidates: Vec<Candidate> = project
            .media
            .iter()
            .map(|media| Candidate::of(Media::clone(media)))
            .collect();
        let first = project.timelines.first().map(|timeline| timeline.rate);
        (candidates, asked.rate.or(first))
    };
    let rate = rate.unwrap_or(Rate { num: 24, den: 1 });
    let shares = shares_of(&candidates);
    let start = asked.start;
    let named = asked.path.clone();
    // The name that is asked for, without the spaces about it: one of nothing is refused.
    let renamed = asked.name.as_deref().map(|name| name.trim().to_owned());
    if renamed.as_deref() == Some("") {
        let fault = Fault::params("the name of the timeline is empty".to_owned());
        return Err(fault.with_data(json!({"reason": "name"})).into());
    }
    // The file is read, and what it wants of the project found, with the state let go.
    let read_file = tokio::task::spawn_blocking(move || {
        // An archive is bytes, and every other file a text.
        let said = if source == Source::Otioz {
            let file = std::fs::File::open(&path)
                .map_err(|error| cannot_read(&named, "read", &error.to_string()))?;
            otio::import_archive_reader(file)
                .map(|timeline| Said {
                    timeline,
                    cdls: BTreeMap::new(),
                    references: BTreeMap::new(),
                })
                .map_err(|error| error.to_string())
        } else if source == Source::Edl {
            let size = std::fs::metadata(&path)
                .map_err(|e| cannot_read(&named, "read", &e.to_string()))?
                .len();
            if size > xml::LONGEST as u64 {
                return Err(cannot_read(&named, "read", "EDL is too large"));
            }
            let bytes =
                std::fs::read(&path).map_err(|e| cannot_read(&named, "read", &e.to_string()))?;
            let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
                let words: Vec<u16> = bytes[2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|b| {
                        if bytes[0] == 0xff {
                            u16::from_le_bytes([b[0], b[1]])
                        } else {
                            u16::from_be_bytes([b[0], b[1]])
                        }
                    })
                    .collect();
                String::from_utf16_lossy(&words)
            } else {
                String::from_utf8_lossy(&bytes).into_owned()
            };
            parsed(text.trim_start_matches('\u{feff}'), source, rate, start).map(|mut said| {
                    if text.contains('\u{fffd}') {
                        said.timeline.notes.push(Note {
                            kind: NoteKind::Reel, place: Place::Timeline,
                            reason: "Some EDL characters could not be decoded. Check reel and clip names or save the file as UTF-8.".into(),
                        });
                    }
                    said
                })
        } else {
            let text = text_of(&path, xml::LONGEST as u64)?;
            parsed(&text, source, rate, start)
        };
        let mut said = said.map_err(|message| {
            let said = format!("{named} cannot be read as a timeline: {message}");
            Fault::new(rpc::CANNOT_READ, said)
                .with_data(json!({"reason": "not_a_timeline", "path": named, "message": message}))
        })?;
        if let Some(name) = renamed {
            said.timeline.name = name;
        }
        // OTIO paths are relative to the interchange file. Never probe from the process
        // working directory, follow a parent reference or follow a link outside this folder.
        if matches!(source, Source::Otio | Source::Otioz) {
            let root = path.parent().and_then(|parent| parent.canonicalize().ok());
            for media in &mut said.timeline.media {
                let relative = Path::new(&media.path);
                if media.path.is_empty() || relative.is_absolute() {
                    continue;
                }
                let resolved = root.as_ref().and_then(|root| {
                    if !relative.components().all(|part| {
                        matches!(
                            part,
                            std::path::Component::Normal(_) | std::path::Component::CurDir
                        )
                    }) {
                        return None;
                    }
                    let file = root.join(relative).canonicalize().ok()?;
                    (file.starts_with(root) && file.is_file()).then_some(file)
                });
                if let Some(file) = resolved {
                    media.path = file.to_string_lossy().into_owned();
                    media.offline = false;
                } else {
                    media.offline = true;
                }
            }
        }
        let wanted = to_model::wanted(&said.timeline, &candidates);
        Ok::<_, Fault>((said, wanted))
    });
    let (said, wanted) = read_file
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, format!("the engine failed: {error}")))??;
    // A file on another computer is not opened, unless media of the project lies on its share:
    // it is offline, as a file that is not there is.
    let (near, far) = near_and_far(wanted.inspect, &shares);
    let far = far_reasons(&said.timeline, &far);
    // Asked only what the file would bring: nothing but the file was read, and nothing changes.
    if asked.dry {
        let told = json!({
            "name": said.timeline.name,
            "media": near,
            "notes": notes_json(&said.timeline.notes),
        });
        return Ok(match connection.queue(rpc::result_line(id, &told)) {
            Ok(()) => Reply::Queued,
            Err(refused) => Reply::Refused(refused),
        });
    }
    let files = inspected(engine, connection, near).await?;
    // The CDLs that are put as nodes: those of the file, where that is asked for.
    let apply = asked.cdl == Some(CdlUse::Apply);
    let none = BTreeMap::new();
    let put = if apply { &said.cdls } else { &none };
    let timeline = &said.timeline;
    // The operations are made of the project as it is once it is locked, and applied at once.
    let mut told: Option<Told> = None;
    let mut state = engine.state.lock().await;
    let checked_revision = state.history.revision();
    let applied =
        state.apply_changes_locked(kind, asked.revision, None, Instant::now(), |project| {
            let candidates: Vec<Candidate> = project
                .media
                .iter()
                .map(|media| Candidate::of(Media::clone(media)))
                .collect();
            let made =
                to_model::import_graded(timeline, &candidates, &files, put).map_err(|error| {
                    Fault::new(rpc::REFUSED, error.to_string())
                        .with_data(json!({"reason": "import"}))
                })?;
            if let Some(approved) = &asked.approved_offline {
                let beside = beside_json(&made.beside);
                if !made.beside.offline.is_empty() && beside["offline"].as_array() != Some(approved)
                {
                    return Err(Fault::new(rpc::REFUSED, "some timeline media is offline")
                        .with_data(
                            json!({"reason": "offline_media", "revision": checked_revision,
                            "offline": beside["offline"]}),
                        ));
                }
            }
            let mut notes = made.notes;
            for note in &mut notes {
                let of_far = match &note.place {
                    Place::Media(media) if note.kind == NoteKind::Offline => far.get(media),
                    _ => None,
                };
                if let Some(why) = of_far {
                    note.reason.clone_from(why);
                }
            }
            // A CDL saturates about the luma of BT.709, and the engine about that of the
            // space that the project works in.
            let saturated = put.values().any(|cdl| (cdl.saturation - 1.0).abs() > 1e-9);
            let elsewhere = if saturated {
                let luma = working(project)?.luma;
                (0..3).any(|i| (luma[i] - cdl::REC709_LUMA[i]).abs() > 1e-6)
            } else {
                false
            };
            if elsewhere {
                notes.push(Note {
                    kind: NoteKind::Grade,
                    place: Place::Timeline,
                    reason: "a CDL saturates about the luma of BT.709, and the project works \
                             in another space: the saturation of the CDLs is about its luma"
                        .to_owned(),
                });
            }
            told = Some(Told {
                notes,
                beside: made.beside,
                clips: made.clips,
            });
            Ok(made
                .ops
                .into_iter()
                .map(Change::Op)
                .collect::<Vec<Change>>())
        });
    let result = match applied {
        Ok(result) => result,
        Err(WorkedOutError::Input(fault)) => return Err(fault.into()),
        Err(WorkedOutError::Apply(fault)) => {
            return Ok(engine.finish(state, connection, rpc::error_line(Some(id), &fault)));
        }
    };
    if let Some(due) = result.due {
        tell_when_due(engine, due);
    }
    let told = told.unwrap_or_default();
    // The id that the engine gave the clip that the file knows as `clip`, if it was put.
    let id_of = |clip: &String| told.clips.get(clip).and_then(|name| result.names.get(name));
    let cdls = said
        .cdls
        .iter()
        .filter_map(|(clip, cdl)| {
            Some(json!({"clip": id_of(clip)?, "cdl": cdl_json(cdl), "applied": apply}))
        })
        .collect();
    let cdl_references = said
        .references
        .iter()
        .filter_map(|(clip, named)| Some(json!({"clip": id_of(clip)?, "id": named})))
        .collect();
    let answer = Imported {
        revision: result.revision,
        done: &result.done,
        next_id: result.next_id,
        names: &result.names,
        clamped: &result.clamped,
        timeline: result.names.get(to_model::TIMELINE).map(String::as_str),
        notes: notes_json(&told.notes),
        beside: beside_json(&told.beside),
        cdls,
        cdl_references,
    };
    let line = rpc::result_line(id, &answer);
    Ok(engine.finish(state, connection, line))
}

/// Answer `timeline.export` or `timeline.import`.
pub(super) async fn call(
    engine: &Engine,
    connection: &Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if method == "timeline.export" {
        export(engine, connection, id, params).await
    } else {
        import(engine, connection, kind, id, params).await
    }
}

#[cfg(test)]
mod tests {
    use clavilux_compose::grade::{evaluate, GradeOptions};
    use clavilux_interchange::cdl::REC709_LUMA;
    use clavilux_model::grade::{Grade, Link, Node, NodeKind, Param, Primaries, OUTPUT, SOURCE};

    use super::*;

    #[test]
    fn desktop_requests_exchange_timelines() {
        use crate::session::desktop_requests::read;

        let _: Import = read("timeline.import");
        let _: Export = read("timeline.export");
    }

    /// A grade of one corrector with the Primaries `primaries`.
    fn grade_of(primaries: &Primaries) -> Grade {
        let mut node = Node::corrector("n1");
        if let NodeKind::Corrector(corrector) = &mut node.kind {
            corrector.primaries = primaries.clone();
        }
        let mut grade = Grade {
            nodes: vec![node],
            links: vec![Link::rgb(SOURCE, "n1"), Link::rgb("n1", OUTPUT)],
        };
        grade.sort_links();
        assert!(grade.is_complete());
        grade
    }

    /// What the interchange crate takes the Primaries to do is what the engine does with them:
    /// `cdl::primaries` against the grade of the compositor, on a lattice of colours, for each
    /// setting alone and for all together, with the S-curve and without, in two working
    /// spaces. Midtone Detail is left at nothing: it is no function of a colour.
    #[test]
    #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
    fn the_primaries_of_the_interchange_are_those_of_the_compositor() {
        fn fixed(value: f64) -> Param {
            Param::Fixed(value)
        }
        /// A setting of the Primaries, by its name.
        type Case = (&'static str, fn(&mut Primaries));
        let cases: [Case; 15] = [
            ("lift", |p| p.lift.r = fixed(0.05)),
            ("gamma", |p| p.gamma.g = fixed(0.1)),
            ("gain", |p| p.gain.b = fixed(1.25)),
            ("offset", |p| p.offset.r = fixed(0.03)),
            ("contrast", |p| p.contrast = fixed(1.2)),
            ("pivot", |p| {
                p.contrast = fixed(0.8);
                p.pivot = fixed(0.5);
            }),
            ("saturation", |p| p.saturation = fixed(0.5)),
            ("hue", |p| p.hue = fixed(0.6)),
            ("lum mix", |p| {
                p.gain.r = fixed(1.3);
                p.lum_mix = fixed(0.0);
            }),
            ("temperature", |p| p.temperature = fixed(500.0)),
            ("tint", |p| p.tint = fixed(-20.0)),
            ("colour boost", |p| p.color_boost = fixed(0.4)),
            ("shadows", |p| p.shadows = fixed(0.3)),
            ("highlights", |p| p.highlights = fixed(-0.3)),
            ("all", |p| {
                p.lift.r = fixed(0.02);
                p.gamma.g = fixed(-0.05);
                p.gain.b = fixed(1.1);
                p.offset.g = fixed(-0.01);
                p.contrast = fixed(1.1);
                p.saturation = fixed(1.2);
                p.temperature = fixed(-300.0);
            }),
        ];
        let spaces = [REC709_LUMA, [0.2627, 0.6780, 0.0593]];
        for (name, change) in cases {
            let mut primaries = Primaries::default();
            change(&mut primaries);
            let grade = grade_of(&primaries);
            for luma in spaces {
                for s_curve_contrast in [true, false] {
                    let working = Working {
                        luma,
                        s_curve_contrast,
                    };
                    let options = GradeOptions {
                        luma: luma.map(|weight| weight as f32),
                        s_curve_contrast,
                    };
                    for index in 0..9_usize.pow(3) {
                        let at =
                            |place: usize| (index / 9_usize.pow(place as u32) % 9) as f64 / 8.0;
                        let colour = [at(0), at(1), at(2)];
                        let ours = cdl::primaries(&primaries, 0.0, &working, colour);
                        let theirs = evaluate(&grade, 0.0, &options, colour.map(|c| c as f32));
                        for channel in 0..3 {
                            let apart = (ours[channel] - f64::from(theirs[channel])).abs();
                            assert!(
                                apart < 2e-4,
                                "{name} at {colour:?}, s-curve {s_curve_contrast}: {ours:?} and \
                                 {theirs:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_file_is_what_its_name_ends_with_and_a_path_is_absolute() {
        let of = |name: &str| source_of(Path::new(name));
        assert_eq!(of("cut.otio"), Some(Source::Otio));
        assert_eq!(of("cut.OTIOZ"), Some(Source::Otioz));
        assert_eq!(of("CUT.EDL"), Some(Source::Edl));
        assert_eq!(of("cut.fcpxml"), Some(Source::Fcpxml));
        assert_eq!(of("cut.fcpxmld"), Some(Source::Fcpxml));
        assert_eq!(of("cut.xml"), None);
        assert_eq!(of("cut"), None);
        assert!(absolute("cut.otio").is_err());
        let params = r#"{"timeline":"t1","format":"marker_edl","cdl":"reference"}"#;
        let asked: Export = serde_json::from_str(params).unwrap();
        assert_eq!(
            (asked.format, asked.cdl, asked.replace),
            (Format::MarkerEdl, Some(Form::Reference), false)
        );
        assert!(serde_json::from_str::<Export>(r#"{"timeline":"t1","format":"aaf"}"#).is_err());
        let asked: Import =
            serde_json::from_str(r#"{"path":"C:/cut.edl","rate":{"num":25,"den":1}}"#).unwrap();
        assert_eq!(asked.rate, Some(Rate { num: 25, den: 1 }));
        assert_eq!(
            (asked.format, asked.start, asked.revision),
            (None, None, None)
        );
    }

    #[test]
    fn a_file_on_another_computer_is_opened_only_where_media_of_the_project_lies_on_its_share() {
        let share = |share: &str| Reach::Share(share.to_owned());
        // Drives, mapped ones among them, are of this computer, as the paths of other systems.
        assert_eq!(reach("C:/films/a.mov"), Reach::Here);
        assert_eq!(reach("Z:\\films\\a.mov"), Reach::Here);
        assert_eq!(reach("/Volumes/films/a.mov"), Reach::Here);
        assert_eq!(reach("\\\\?\\C:\\films\\a.mov"), Reach::Here);
        assert_eq!(reach("//./d:"), Reach::Here);
        // A share, written in every way that names it.
        assert_eq!(reach("\\\\Far\\Films\\a.mov"), share("far/films"));
        assert_eq!(reach("//far/films/a.mov"), share("far/films"));
        assert_eq!(reach("\\\\?\\UNC\\far\\films\\a.mov"), share("far/films"));
        assert_eq!(reach("//./unc/FAR/films/a.mov"), share("far/films"));
        assert_eq!(reach("\\\\10.0.0.7\\c$\\a.mov"), share("10.0.0.7/c$"));
        // Another host through the namespaces of devices, or one that names no share.
        for elsewhere in [
            "\\\\?\\GLOBALROOT\\Device\\Mup\\far\\films\\a.mov",
            "\\\\.\\pipe\\far",
            "\\\\far",
            "\\\\far\\",
            "//",
        ] {
            assert_eq!(reach(elsewhere), Reach::Elsewhere, "{elsewhere}");
        }
        // The shares that media of the project lies on are opened, in any case and either
        // slash; no other, nor anything elsewhere.
        let lying = |path: &str| {
            let media = json!({
                "id": "m1", "path": path, "name": "a.mov", "bin": null, "mark_in": null,
                "mark_out": null,
                "identity": { "size": 1, "modified_us": 1, "digest": "0".repeat(64) },
                "facts": {
                    "duration": { "ticks": 15360, "scale": 15360 },
                    "video": {
                        "width": 1920, "height": 1080, "rate": { "num": 25, "den": 1 },
                        "codec": "h264", "bits": 8, "rotation": 0,
                    },
                },
            });
            Candidate::of(serde_json::from_value(media).unwrap())
        };
        let project = [lying("\\\\Near\\Films\\a.mov"), lying("C:/films/b.mov")];
        let shares = shares_of(&project);
        assert_eq!(shares, BTreeSet::from(["near/films".to_owned()]));
        let inspect = [
            "C:/films/c.mov",
            "//near/films/d.mov",
            "//?/UNC/NEAR/FILMS/e.mov",
            "//near/other/f.mov",
            "//far/films/g.mov",
            "//?/GLOBALROOT/Device/Mup/near/films/h.mov",
        ];
        let (near, far) = near_and_far(inspect.map(str::to_owned).to_vec(), &shares);
        assert_eq!(near, &inspect[..3]);
        assert_eq!(far, &inspect[3..]);
        // A project with no media on a share opens none.
        let (near, far) = near_and_far(inspect.map(str::to_owned).to_vec(), &BTreeSet::new());
        assert_eq!(near, &inspect[..1]);
        assert_eq!(far, &inspect[1..]);
    }

    #[test]
    fn a_file_that_is_longer_than_any_timeline_is_refused_before_it_is_read() {
        let dir = tempfile::tempdir().unwrap();
        // No text, so that it is refused as none where it is read.
        let file = dir.path().join("cut.edl");
        std::fs::write(&file, [0xff_u8; 8]).unwrap();
        let why = |path: &Path, most: u64| {
            let data = text_of(path, most).unwrap_err().data.unwrap();
            assert_eq!(data["reason"], "read");
            data["message"].as_str().unwrap().to_owned()
        };
        assert_eq!(
            why(&file, 7),
            "8 bytes is longer than any timeline (7 at most)"
        );
        assert!(!why(&file, 8).contains("longer"), "{}", why(&file, 8));
        // Of a folder it is the file in it that is too long, where there is one.
        let folder = dir.path().join("cut.fcpxmld");
        std::fs::create_dir(&folder).unwrap();
        assert!(!why(&folder, 7).contains("longer"), "{}", why(&folder, 7));
        std::fs::write(folder.join("Info.fcpxml"), "<fcpxml>").unwrap();
        assert!(why(&folder, 7).starts_with("8 bytes is longer"));
        assert_eq!(text_of(&folder, 8).unwrap(), "<fcpxml>");
    }

    #[test]
    fn a_timeline_is_written_as_each_format_with_what_the_file_does_not_carry() {
        let mut project = Project::sample();
        let asked = |format: Format, cdl: Option<Form>| Export {
            timeline: "t1".into(),
            format,
            track: None,
            cdl,
            path: None,
            replace: false,
            luts: None,
            flatten: false,
        };
        // The gain of the first clip, which a CDL says exactly where Lum Mix is 0.
        let grade = {
            let mut primaries = Primaries::default();
            primaries.gain.r = Param::Fixed(1.25);
            primaries.lum_mix = Param::Fixed(0.0);
            grade_of(&primaries)
        };
        let clip = project.timelines[0].tracks[0].clips[0].id.clone();
        project.timelines[0].tracks[0].clips[0].grade = grade;
        let otio = written(&project, &asked(Format::Otio, None)).unwrap();
        assert!(otio.text.contains("\"OTIO_SCHEMA\": \"Timeline.1\""));
        let fcpxml = written(&project, &asked(Format::Fcpxml, None)).unwrap();
        assert!(fcpxml.text.contains("<fcpxml version=\"1.10\">"));
        let plain = written(&project, &asked(Format::Edl, None)).unwrap();
        assert!(plain.text.starts_with("TITLE: "));
        assert!(!plain.text.contains("ASC_SOP"));
        let graded = written(&project, &asked(Format::Edl, Some(Form::Comments))).unwrap();
        assert!(graded
            .text
            .contains("*ASC_SOP (1.250000 1.000000 1.000000)(0.000000 0.000000 0.000000)"));
        let named = written(&project, &asked(Format::Edl, Some(Form::Reference))).unwrap();
        assert!(named.text.contains("*ASC_CC_XML "));
        let collection = written(&project, &asked(Format::Ccc, None)).unwrap();
        assert!(collection.text.contains("<ColorCorrectionCollection"));
        assert!(collection
            .text
            .contains("<Slope>1.250000 1.000000 1.000000</Slope>"));
        let list = written(&project, &asked(Format::Cdl, None)).unwrap();
        assert!(list.text.contains("<ColorDecisionList"));
        let markers = written(&project, &asked(Format::MarkerEdl, None)).unwrap();
        assert!(markers.text.starts_with("TITLE: "));
        let listed = written(&project, &asked(Format::MarkerCsv, None)).unwrap();
        assert!(listed
            .text
            .starts_with("Timecode,Frames,Color,Name,Notes,Track,Clip\r\n"));
        // What the project has beyond what is exchanged, the grade of the clip, is told apart
        // from what a file lacks.
        let beyond: Vec<_> = graded
            .beyond
            .iter()
            .map(|note| (note.kind, note.place.clone()))
            .collect();
        let of_clip = Place::Item {
            track: project.timelines[0].tracks[0].id.clone(),
            item: clip,
        };
        assert!(beyond.contains(&(NoteKind::Grade, of_clip)), "{beyond:?}");
        // A timeline that is not there, and a track that is not one of picture, are refused.
        let mut missing = asked(Format::Otio, None);
        missing.timeline = "t9".into();
        assert_eq!(
            written(&project, &missing).err().unwrap().data.unwrap()["reason"],
            "timeline"
        );
        let mut wrong = asked(Format::Edl, None);
        wrong.track = Some("A9".into());
        assert_eq!(
            written(&project, &wrong).err().unwrap().data.unwrap()["reason"],
            "edl"
        );
    }

    #[test]
    fn the_grade_of_each_graded_clip_is_baked_as_a_lut_beside_the_export() {
        let dir = tempfile::tempdir().unwrap();
        let places = LutPlaces::new(dir.path());
        let mut project = Project::sample();
        let mut primaries = Primaries::default();
        primaries.gain.r = Param::Fixed(1.25);
        project.timelines[0].tracks[0].clips[0].grade = grade_of(&primaries);
        let asked = Export {
            timeline: "t1".into(),
            format: Format::Otio,
            track: None,
            cdl: None,
            path: None,
            replace: false,
            luts: None,
            flatten: false,
        };
        // The one clip of picture that is graded, named by the timeline and the clip.
        let (written, notes) = luts_of(&project, dir.path(), &places, &asked, dir.path()).unwrap();
        let file = dir.path().join("Timeline 1.c1.cube");
        assert_eq!(
            written,
            [json!({"track": "V1", "clip": "c1", "path": file})]
        );
        let cube = std::fs::read_to_string(&file).unwrap();
        assert!(
            cube.contains("LUT_3D_SIZE 33"),
            "{}",
            &cube[..cube.len().min(200)]
        );
        let told: Vec<_> = notes
            .iter()
            .map(|note| (note.kind, note.reason.as_str()))
            .collect();
        assert_eq!(
            told,
            [(
                NoteKind::Grade,
                "its grade is written as the LUT Timeline 1.c1.cube"
            )]
        );
        // A cube that is there is not written over unless `luts.replace` asks for it, whatever
        // the `replace` of the export says: nothing is written, and the refusal names it.
        std::fs::write(&file, "a LUT of the user").unwrap();
        let over = Export {
            replace: true,
            ..asked
        };
        let refused = luts_of(&project, dir.path(), &places, &over, dir.path())
            .err()
            .unwrap();
        assert_eq!(refused.code, rpc::REFUSED);
        assert_eq!(
            refused.data.unwrap(),
            json!({"reason": "luts_exist", "files": [file], "of": 1})
        );
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "a LUT of the user");
        let over = Export {
            luts: Some(Luts {
                folder: String::new(),
                replace: true,
            }),
            ..over
        };
        let (again, _) = luts_of(&project, dir.path(), &places, &over, dir.path()).unwrap();
        assert_eq!(again.len(), 1);
        assert!(std::fs::read_to_string(&file)
            .unwrap()
            .contains("LUT_3D_SIZE 33"));
        // A folder that is not there is refused.
        let nowhere = dir.path().join("nowhere");
        let refused = luts_of(&project, dir.path(), &places, &over, &nowhere);
        assert_eq!(
            refused.err().unwrap().data.unwrap()["reason"],
            "not_a_folder"
        );
        // A name keeps the letters of every script, as the films of an export of each clip do.
        assert_eq!(crate::render::safe_name("My cut: 2"), "My cut_ 2");
        assert_eq!(crate::render::safe_name(" 剪辑/カット. "), "剪辑_カット");
        let params = r#"{"path":"C:/cut.edl","cdl":"apply","name":"Reel 2"}"#;
        let asked: Import = serde_json::from_str(params).unwrap();
        assert_eq!(asked.cdl, Some(CdlUse::Apply));
        assert_eq!(asked.name.as_deref(), Some("Reel 2"));
        assert!(!asked.dry);
        let params = r#"{"path":"C:/cut.edl","dry":true}"#;
        assert!(serde_json::from_str::<Import>(params).unwrap().dry);
        let params = r#"{"timeline":"t1","format":"marker_csv"}"#;
        let asked: Export = serde_json::from_str(params).unwrap();
        assert_eq!(asked.format, Format::MarkerCsv);
    }

    #[test]
    fn each_clip_has_a_lut_of_its_own_in_the_folder_whatever_its_id_is() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().join("luts");
        std::fs::create_dir(&folder).unwrap();
        // As they are, the first two lead out of the folder, the second on Windows to a file
        // that is no `.cube`, and the last three are one name once they are cleaned (and, but
        // for their case, the last two are one name in themselves).
        let ids = ["x/../../look", "x/../../look\0", "a/b", "a_b", "A_B"];
        let names = [
            "Timeline 1.x_.._.._look.cube",
            "Timeline 1.x_.._.._look_.cube",
            "Timeline 1.a_b.cube",
            "Timeline 1.a_b-2.cube",
            "Timeline 1.A_B-3.cube",
        ];
        let mut project = Project::sample();
        let mut primaries = Primaries::default();
        primaries.gain.r = Param::Fixed(1.25);
        let mut graded = clavilux_model::Clip::clone(&project.timelines[0].tracks[0].clips[0]);
        graded.grade = grade_of(&primaries);
        graded.length = 10;
        let clips = (0..).zip(ids).map(|(place, id)| clavilux_model::Clip {
            id: id.to_owned(),
            start: place * 10,
            ..graded.clone()
        });
        project.timelines[0].tracks[0].clips = clavilux_model::shared::shared(clips);
        let asked = Export {
            timeline: "t1".into(),
            format: Format::Otio,
            track: None,
            cdl: None,
            path: None,
            replace: true,
            luts: None,
            flatten: false,
        };
        let places = LutPlaces::new(dir.path());
        let (written, _) = luts_of(&project, dir.path(), &places, &asked, &folder).unwrap();
        let wanted: Vec<_> = ids
            .iter()
            .zip(names)
            .map(|(id, name)| json!({"track": "V1", "clip": id, "path": folder.join(name)}))
            .collect();
        assert_eq!(written, wanted);
        // They are there, none written over another, and nothing is beside the folder.
        let listed = |folder: &Path| -> BTreeSet<String> {
            let entries = std::fs::read_dir(folder).unwrap();
            entries
                .map(|entry| entry.unwrap().file_name().into_string().unwrap())
                .collect()
        };
        assert_eq!(listed(&folder), BTreeSet::from(names.map(str::to_owned)));
        assert_eq!(listed(dir.path()), BTreeSet::from(["luts".to_owned()]));
    }
}

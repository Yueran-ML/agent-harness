//! `timeline.export` and `timeline.import`: a timeline of the project written as the files that
//! other editors exchange, and one read from them (`columbina_interchange`).
//!
//! `timeline.export` changes nothing: the timeline as the project has it now is written as
//! OTIO, as FCPXML, as the EDL of one track of picture (with the CDLs of its clips, where they
//! are asked for), as the EDL of its markers, or as the CDLs of the clips of a track alone, in
//! a `.cdl` or a `.ccc`. The text is answered, or written to the file that is named, with what
//! the file does not carry. The CDL of a clip is that of the Primaries of its first corrector
//! (`cdl::from_grade`), in the working space that the engine grades in: the luma of the
//! project's timeline space and its "Use S-curve for contrast".
//!
//! `timeline.import` adds a timeline, and the files that it is cut from that the project has
//! not, in one transaction, which is one step to undo: the file is read, the media that the
//! project has is found (`to_model::wanted`), the files that it has not are read as
//! `media.inspect` reads them, each alone, so that one that is not there leaves its clips
//! out and not the whole import, and the operations are made of the project as it then is
//! (`to_model::import`), while it is locked. It answers as `transaction.apply` does, with
//! what was not carried and what the project cannot hold beside it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use columbina_interchange::cdl::{self, Cdl, Fit, Working};
use columbina_interchange::edl::{self, CdlForm};
use columbina_interchange::ir::{Note, NoteKind, Place, Timeline};
use columbina_interchange::to_model::{self, Beside, Candidate, Inspected};
use columbina_interchange::{fcpxml, from_model, otio};
use columbina_model::keyframes::KeyClock;
use columbina_model::{Change, Project, Rate};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::{
    cannot_read, read, tell_when_due, wait_for, Connection, Engine, Kind, Reply, WorkedOutError,
};
use crate::rpc::{self, Fault};

/// What `timeline.export` takes.
const EXPORT_TAKES: &str = r#"{"timeline":"t1","format":"otio"|"edl"|"fcpxml"|"marker_edl"|"cdl"|"ccc","track"?:"V1","cdl"?:"comments"|"reference","path"?:"<file>","replace"?:false}"#;

/// What `timeline.import` takes.
const IMPORT_TAKES: &str = r#"{"path":"<file>","format"?:"otio"|"edl"|"fcpxml","rate"?:{"num":25,"den":1},"start"?:90000,"revision"?:12}"#;

/// What a timeline is written as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Format {
    Otio,
    Edl,
    Fcpxml,
    MarkerEdl,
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
}

/// What a file is read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Source {
    Otio,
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
    /// The revision that the project is to be at, as `transaction.apply` takes one.
    #[serde(default)]
    revision: Option<u64>,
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

/// A note as it is answered: its kind, what it is of, and its reason.
fn note_json(note: &Note) -> Value {
    let place = match &note.place {
        Place::Timeline => json!({"timeline": true}),
        Place::Track(track) => json!({"track": track}),
        Place::Item { track, item } => json!({"track": track, "item": item}),
        Place::Media(media) => json!({"media": media}),
    };
    json!({"kind": note.kind.name(), "place": place, "reason": note.reason})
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
    }
    Ok((cdls, notes))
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
    let timeline = from_model::timeline(project, &asked.timeline)
        .map_err(|error| refused("timeline", error.to_string()))?;
    // The track of an EDL, and of CDLs: the one that is named, or the first of picture.
    let track = || {
        let first = timeline
            .tracks
            .iter()
            .find(|track| track.kind == columbina_interchange::ir::TrackKind::Video);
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
        Format::Edl => {
            let track = track()?;
            match asked.cdl {
                None => {
                    let exported = edl::export(&timeline, &track).map_err(of_edl)?;
                    (exported.text, exported.notes)
                }
                Some(form) => {
                    let (cdls, told) = cdls_of(project, &asked.timeline, &track)?;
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
            let (cdls, told) = cdls_of(project, &asked.timeline, &track)?;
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

/// `timeline.export`.
async fn export(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let asked: Export = rpc::params("timeline.export", EXPORT_TAKES, params)?;
    let path = asked.path.as_deref().map(absolute).transpose()?;
    let project = engine.state.lock().await.history.project().clone();
    // Written, and put where it is asked for, on a thread of its own.
    let made = tokio::task::spawn_blocking(move || {
        let written = written(&project, &asked)?;
        let mut result = json!({
            "notes": notes_json(&written.notes),
            "beyond": notes_json(&written.beyond),
        });
        match path {
            Some(path) => {
                if path.exists() && !asked.replace {
                    let message = format!("{} is there", path.display());
                    let data = json!({"reason": "exists", "path": path});
                    return Err(Fault::new(rpc::REFUSED, message).with_data(data));
                }
                std::fs::write(&path, written.text.as_bytes()).map_err(|error| {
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
        "edl" => Some(Source::Edl),
        "fcpxml" | "fcpxmld" => Some(Source::Fcpxml),
        _ => None,
    }
}

/// The text of the file at `path`: of the `Info.fcpxml` in it, where it is a folder, as an
/// `.fcpxmld` is.
fn text_of(path: &Path) -> Result<String, Fault> {
    let file = if path.is_dir() {
        path.join("Info.fcpxml")
    } else {
        path.to_owned()
    };
    std::fs::read_to_string(&file)
        .map_err(|error| cannot_read(&file.display().to_string(), "read", &error.to_string()))
}

/// The timeline that `text` writes, read as `source`: an EDL at `rate`, from `start`.
fn parsed(text: &str, source: Source, rate: Rate, start: Option<i64>) -> Result<Timeline, String> {
    match source {
        Source::Otio => otio::import(text).map_err(|error| error.to_string()),
        Source::Fcpxml => fcpxml::import(text).map_err(|error| error.to_string()),
        Source::Edl => edl::import(text, &edl::Options { rate, start })
            .map(|read| read.timeline)
            .map_err(|error| error.to_string()),
    }
}

/// Each of the files at `paths` as media, as `media.inspect` reads one, or none where it is
/// not there or cannot be read: one after another, each as files are read for an import.
async fn inspected(engine: &Engine, paths: Vec<String>) -> Vec<Inspected> {
    let mut files = Vec::with_capacity(paths.len());
    for path in paths {
        let found = if Path::new(&path).is_absolute() {
            let permit = Arc::clone(&engine.reading)
                .acquire_owned()
                .await
                .expect("the semaphore is never closed");
            let gate = engine.read_gate.clone();
            let file = path.clone();
            let task = tokio::task::spawn_blocking(move || {
                let _permit = permit;
                if let Some(gate) = gate {
                    wait_for(&gate);
                }
                read(&file).ok()
            });
            task.await.ok().flatten()
        } else {
            None
        };
        files.push(Inspected {
            path,
            found: found.map(Candidate::of),
        });
    }
    files
}

/// `timeline.import`.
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
            "{} is not named as an .otio, an .edl or an .fcpxml is: say its format",
            path.display()
        ))
        .with_data(json!({"reason": "format", "path": path}))
    })?;
    // The media that the project has, and the rate that an EDL is read at where none is given.
    let (candidates, rate) = {
        let state = engine.state.lock().await;
        let project = state.history.project();
        let candidates: Vec<Candidate> = project.media.iter().cloned().map(Candidate::of).collect();
        let first = project.timelines.first().map(|timeline| timeline.rate);
        (candidates, asked.rate.or(first))
    };
    let rate = rate.unwrap_or(Rate { num: 24, den: 1 });
    let start = asked.start;
    let named = asked.path.clone();
    // The file is read, and what it wants of the project found, with the state let go.
    let read_file = tokio::task::spawn_blocking(move || {
        let text = text_of(&path)?;
        let timeline = parsed(&text, source, rate, start).map_err(|message| {
            let said = format!("{named} cannot be read as a timeline: {message}");
            Fault::new(rpc::CANNOT_READ, said)
                .with_data(json!({"reason": "not_a_timeline", "path": named, "message": message}))
        })?;
        let wanted = to_model::wanted(&timeline, &candidates);
        Ok::<_, Fault>((timeline, wanted))
    });
    let (timeline, wanted) = read_file
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, format!("the engine failed: {error}")))??;
    let files = inspected(engine, wanted.inspect).await;
    // The operations are made of the project as it is once it is locked, and applied at once.
    let mut told: Option<(Vec<Note>, Beside)> = None;
    let mut state = engine.state.lock().await;
    let applied =
        state.apply_changes_locked(kind, asked.revision, None, Instant::now(), |project| {
            let candidates: Vec<Candidate> =
                project.media.iter().cloned().map(Candidate::of).collect();
            let made = to_model::import(&timeline, &candidates, &files).map_err(|error| {
                Fault::new(rpc::REFUSED, error.to_string()).with_data(json!({"reason": "import"}))
            })?;
            told = Some((made.notes, made.beside));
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
    let (notes, beside) = told.unwrap_or_default();
    let answer = Imported {
        revision: result.revision,
        done: &result.done,
        next_id: result.next_id,
        names: &result.names,
        clamped: &result.clamped,
        timeline: result.names.get(to_model::TIMELINE).map(String::as_str),
        notes: notes_json(&notes),
        beside: beside_json(&beside),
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
    use columbina_compose::grade::{evaluate, GradeOptions};
    use columbina_interchange::cdl::REC709_LUMA;
    use columbina_model::grade::{Grade, Link, Node, NodeKind, Param, Primaries, OUTPUT, SOURCE};

    use super::*;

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
    fn a_timeline_is_written_as_each_format_with_what_the_file_does_not_carry() {
        let mut project = Project::sample();
        let asked = |format: Format, cdl: Option<Form>| Export {
            timeline: "t1".into(),
            format,
            track: None,
            cdl,
            path: None,
            replace: false,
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
}

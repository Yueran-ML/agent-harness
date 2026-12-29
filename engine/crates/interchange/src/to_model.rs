//! What is exchanged made into what an import does to a project ([`crate::ir`] to the model).
//!
//! # The transaction
//!
//! An import is one transaction of the engine (`transaction.apply`, PROTOCOL "Names of a
//! transaction"), so that it is one step to undo, as the migration of old projects is
//! (`clavilux.video.migrate`): the files of the timeline that the project does not have are
//! inspected (`media.inspect`, which changes nothing), each is added (`add_media`) under a
//! name of the transaction, `$media1`, and the timeline is added whole (`add_timeline`) with
//! its clips naming their media by those names or by the ids of the media that the project
//! has already. Nothing here calls the engine: [`wanted`] says which files to inspect,
//! and [`import`], given what the inspection found, makes the operations as the model has
//! them ([`Op`]), which are written as the engine reads them.
//!
//! The timeline is `$timeline`, and each of its clips, transitions and subtitles has a name
//! too (`$clip1`, `$transition1`, `$cue1`), so that what follows the transaction can name
//! them by the ids that the engine answers. A name is named only by a later operation, so the
//! clips of a group of linked clips are put in their group after the timeline is added, each
//! by an operation of its own (`set_clip` with `link`, `$link1`).
//!
//! # Multicam clips
//!
//! Each multicam clip of what is imported ([`Timeline::multicams`]) is added before the
//! timeline, as a timeline of its own that is one (`$multicam1`, `$multicam2`, …): its tracks
//! as those of the timeline are made, its angles named as they were (`Angle 1` for one with no
//! name), each with the tracks that it had, synced by timecode, at the root of the media pool.
//! A clip of it ([`Content::Multicam`]) is a clip of the track of its angle there
//! (`Source::Nested`), from the place that it shows, counted in the 1024 parts of a frame of
//! the multicam clip that the model counts it in. A multicam clip that the model refuses is
//! left out, with its clips, which is noted. Its media is found and added as the media of
//! the timeline is.
//!
//! # The media
//!
//! Media of the timeline is first looked for among the media of the project
//! ([`match_media`]): by its reel and the timecode of what is shown of it; then by its name,
//! which is the name of the clip in the file of another editor; then by the name of its file.
//! What is not found so is inspected by its path; what is not there is offline, and its clips
//! are left out of the timeline, as gaps, and given back beside it.
//!
//! A clip is put where its source timecode says: so many frames after the first frame of the
//! file, whose own timecode is that of the media of the project where that is known, else what
//! the file that is imported says of it, else `00:00:00:00`. A clip that so lies outside its
//! file is left out and noted. The rate of the timeline is kept whatever the rates of its
//! media: a clip shows the same times of its source, which is noted for media of another rate.
//!
//! # What the model takes
//!
//! Each clip and each transition is tried on a project of its own before it is put on the
//! timeline, by the model's own operation: what the model refuses (a speed beyond what it
//! plays, a title on a track of sound, a transition with no more of its sources to show) is
//! left out with the model's reason. A thing that carries what the project keeps of it
//! (`native`) is added as that, so that a file of the studio comes back whole.
//!
//! # Markers, names and the start timecode
//!
//! The timeline that is added starts at the timecode that the file says, counted within the
//! day, and has its markers; each clip has its name of its own and its markers, which the
//! model keeps at places of the source of the clip ([`clavilux_model::marker`]): a marker at
//! a frame of the clip is put at the place that the frame shows. One place has one marker
//! there: of two at one place the later is put at the next that is free, which is noted.
//! Every marker is added without an id, for the engine to give it one, also those of a clip
//! that carries what its project kept of it, whose ids were of that project.
//!
//! # Ids of another project
//!
//! A clip that carries what its project kept of it (`native`) carries the ids of the nodes of
//! its grade and of its composition, which that project made: `n12`. The engine takes no id
//! of the shape of those that it makes, a letter and a number, unless it has made it, so
//! that such a clip would be refused by a project whose counter is not past them. Each such
//! id is therefore given anew, as `in12`, which the engine never makes, and whatever names
//! the node (the links of the grade and of the composition, and what follows a Tracker) names
//! it by its new id. So are the nodes of the grade of the timeline. The other ids of a clip
//! are given by the transaction (its own, its group of linked clips) or by the engine (its
//! markers), and the group that it is graded in is taken away.
//!
//! # The CDLs of an EDL
//!
//! Where the caller gives the CDL of a clip ([`import_graded`]), it is put as a corrector at
//! the head of the grade of the clip, labelled `CDL`, with the Primaries that say it
//! ([`crate::cdl::to_primaries`]); what they do not say exactly is noted.
//!
//! # What the model cannot hold
//!
//! Media whose file is not there, and the clips that were left out, are given back beside
//! the operations ([`Beside`]).

use std::collections::{BTreeMap, BTreeSet};

use clavilux_model::footage::nested_scale;
use clavilux_model::grade::{
    Grade, Interp, Key, Link, Node, NodeKind, Port, Primaries, LONGEST_LABEL, SOURCE,
};
use clavilux_model::marker::{LONGEST_NAME, LONGEST_NOTE, MOST_MARKERS};
use clavilux_model::multicam::{LONGEST_ANGLE_NAME, MOST_ANGLES};
use clavilux_model::retime::Retime;
use clavilux_model::shared::shared;
use clavilux_model::Shared;
use clavilux_model::{
    apply, span, Angle as ModelAngle, AudioKey, AudioParam, Clip as ModelClip, Composite, Cue,
    KeyInterp, Marker as ModelMarker, MarkerColor, Media as ModelMedia, Multicam as ModelMulticam,
    Op, Param, Project, Rate, Rgba, Source, SyncBy, Time, Timecode as ModelTimecode,
    Timeline as ModelTimeline, Track as ModelTrack, TrackKind as ModelTrackKind,
    Transition as ModelTransition,
};
use serde_json::{json, Value};

use crate::cdl::{self, Cdl};
use crate::ir::{
    Clip, Content, Item, Keyed, Marker, Media, Multicam, Note, NoteKind, Place, SourceRange,
    Timeline, Timing, Track, TrackKind, Transition, TransitionKind,
};
/// Imported IR paths are already decoded. Accept file URLs from other producers too.
fn path_of_url(path: &str) -> String {
    if path.starts_with("file:") {
        crate::otio::path_of_url(path)
    } else if cfg!(windows) || path.as_bytes().get(1) == Some(&b':') {
        path.replace('\\', "/")
    } else {
        path.to_owned()
    }
}

/// Whether an imported media path names one of the files returned by [`wanted`].
/// Use the same URL decoding and path comparison as inspection and deduplication.
#[must_use]
pub fn among_files(path: &str, files: &[String]) -> bool {
    let named = path_of_url(path);
    files
        .iter()
        .any(|file| *file == named || same_path(&named, file))
}

/// The name of the timeline in the transaction.
pub const TIMELINE: &str = "$timeline";

/// Media that an import may cut from: media of the project, or a file that was inspected for
/// it, with the timecode and the reel that it is matched by.
#[derive(Clone, Debug, PartialEq)]
pub struct Candidate {
    /// The media, as the project has it or as `media.inspect` answered it (with no id).
    pub media: ModelMedia,
    /// The number of its first frame as its own timecode counts it, where that is known: what
    /// its facts say ([`Candidate::of`]), unless the caller knows better.
    pub start: Option<i64>,
    /// The name of its reel, where it has one: what its facts say, likewise.
    pub reel: Option<String>,
}

impl Candidate {
    /// Media as the model keeps it: its timecode and its reel are those that its facts say of
    /// its file, where they say any.
    #[must_use]
    pub fn of(media: ModelMedia) -> Self {
        Self {
            start: media.facts.timecode.map(|timecode| timecode.frame),
            reel: media.facts.reel.clone(),
            media,
        }
    }
}

/// How media of a file was found among the media of a project.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MatchedBy {
    /// By its reel, the timecode of the candidate covering what the clips show of it.
    ReelAndTimecode,
    /// By its name, which is the name of the clip in the file of another editor.
    ClipName,
    /// By the name of its file, whatever folder it is in.
    FileName,
}

/// The name of a file without its folders.
fn file_name(path: &str) -> &str {
    path.rsplit(['/', '\\']).next().unwrap_or(path)
}

fn same_path(a: &str, b: &str) -> bool {
    let (a, b) = (a.replace('\\', "/"), b.replace('\\', "/"));
    if a.is_empty() || !(a.starts_with('/') || a.as_bytes().get(1) == Some(&b':')) {
        return false;
    }
    if cfg!(windows) || a.as_bytes().get(1) == Some(&b':') {
        a.eq_ignore_ascii_case(&b)
    } else {
        a == b
    }
}

/// The rate that the frames of `media` are counted at: that of its picture, where it has
/// pictures that follow one another, else that of the timeline.
fn frames_of(media: &Media, timeline: Rate) -> Rate {
    media
        .video
        .filter(|picture| !picture.still)
        .map_or(timeline, |picture| picture.rate)
}

/// The first frame of `media` that a clip of `timeline` shows and the frame after the last,
/// as its timecode numbers them; none where no clip shows it.
fn shown_of(
    timeline: &Timeline,
    media: &Media,
    rate: Rate,
) -> Result<Option<(i64, i64)>, crate::timecode::TimecodeError> {
    let first = media.start.unwrap_or(0);
    timeline
        .tracks
        .iter()
        .flat_map(|track| &track.items)
        .filter_map(|item| match item {
            Item::Clip(clip) => match &clip.content {
                Content::Media { media: id, range } if *id == media.id => {
                    if let Some((start, end, _)) = clip.edl_source {
                        use crate::timecode::Counting;
                        let count = Counting::of(rate, start.drop_frame)
                            .or_else(|_| Counting::of(rate, false));
                        return Some(count.and_then(|c| Ok((c.frame(start)?, c.frame(end)?))));
                    }
                    Some(Ok((
                        first.saturating_add(range.first_frame(rate)),
                        first.saturating_add(range.end_frame(rate)),
                    )))
                }
                _ => None,
            },
            _ => None,
        })
        .try_fold(None, |span: Option<(i64, i64)>, pair| {
            let (from, to) = pair?;
            Ok(Some(span.map_or((from, to), |(begin, end)| {
                (from.min(begin), to.max(end))
            })))
        })
}

/// The candidate that `media` of `timeline` is, and how it was found: the first whose reel is
/// the media's and whose timecode covers what the clips show of it; else the first of the
/// media's name; else the first whose file is named as the media's. Names are compared
/// whatever their case. None where it is none of them.
#[must_use]
pub fn match_media(
    timeline: &Timeline,
    media: &Media,
    candidates: &[Candidate],
) -> Option<(usize, MatchedBy)> {
    let same = |a: &str, b: &str| !a.is_empty() && a.eq_ignore_ascii_case(b);
    let reported = frames_of(media, timeline.rate);
    let by_reel = |candidate: &Candidate| {
        let (Some(reel), Some(theirs), Some(start)) =
            (&media.reel, &candidate.reel, candidate.start)
        else {
            return false;
        };
        if !same(reel, theirs) {
            return false;
        }
        let rate = candidate
            .media
            .facts
            .video
            .as_ref()
            .map_or(reported, |v| v.rate);
        let (first, end) = match shown_of(timeline, media, rate) {
            Err(_) => return false,
            Ok(None) => return true,
            Ok(Some(span)) => span,
        };
        let lasts = SourceRange {
            start: Time {
                ticks: 0,
                scale: candidate.media.facts.duration.scale,
            },
            duration: candidate.media.facts.duration,
        };
        start <= first && end <= start.saturating_add(lasts.end_frame(rate))
    };
    let by_name = |candidate: &Candidate| same(&media.name, &candidate.media.name);
    let path = path_of_url(&media.path);
    let by_file = |candidate: &Candidate| same(file_name(&path), file_name(&candidate.media.path));
    let found = |rule: &dyn Fn(&Candidate) -> bool, by: MatchedBy| {
        candidates.iter().position(rule).map(|index| (index, by))
    };
    found(&|c| same_path(&path, &c.media.path), MatchedBy::FileName)
        .or_else(|| found(&by_reel, MatchedBy::ReelAndTimecode))
        .or_else(|| found(&by_name, MatchedBy::ClipName))
        .or_else(|| found(&by_file, MatchedBy::FileName))
}

/// Media of a timeline that is media of the project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Matched {
    /// The media of the timeline, by its id there.
    pub media: String,
    /// The media of the project, by its id.
    pub with: String,
    /// How it was found.
    pub by: MatchedBy,
}

/// What an import needs before it is made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Wanted {
    /// The media of the timeline that the project has.
    pub matched: Vec<Matched>,
    /// Files to inspect once, including original paths with only a name match in the project.
    pub inspect: Vec<String>,
}

/// The media of `timeline` and of its multicam clips, each once by its id, with the timeline
/// whose clips show it.
fn every_media(timeline: &Timeline) -> Vec<(&Timeline, &Media)> {
    let mut every: Vec<(&Timeline, &Media)> = timeline
        .media
        .iter()
        .map(|media| (timeline, media))
        .collect();
    for multicam in &timeline.multicams {
        for media in &multicam.timeline.media {
            if !every.iter().any(|(_, seen)| seen.id == media.id) {
                every.push((&multicam.timeline, media));
            }
        }
    }
    every
}

/// Which media of `timeline`, and of its multicam clips, are media of `project`, and which
/// files are to be inspected.
#[must_use]
pub fn wanted(timeline: &Timeline, project: &[Candidate]) -> Wanted {
    let mut wanted = Wanted::default();
    for (owner, media) in every_media(timeline) {
        let named = path_of_url(&media.path);
        let pending = !wanted
            .inspect
            .iter()
            .any(|path| *path == named || same_path(&named, path));
        if let Some((index, by)) = match_media(owner, media, project) {
            if by != MatchedBy::ReelAndTimecode
                && !same_path(&named, &project[index].media.path)
                && std::path::Path::new(&named).is_absolute()
                && pending
            {
                wanted.inspect.push(named);
            }
            wanted.matched.push(Matched {
                media: media.id.clone(),
                with: project[index].media.id.clone(),
                by,
            });
            continue;
        }
        if pending
            && !named.is_empty()
            && !(media.offline && std::path::Path::new(&named).is_relative())
        {
            wanted.inspect.push(named);
        }
    }
    wanted
}

/// A file that was inspected for an import.
#[derive(Clone, Debug, PartialEq)]
pub struct Inspected {
    /// Its path, as [`Wanted::inspect`] gave it.
    pub path: String,
    /// What was found there, or none where the file is not there or cannot be read.
    pub found: Option<Candidate>,
}

/// A clip that an import left out of its timeline.
#[derive(Clone, Debug, PartialEq)]
pub struct LeftOut {
    /// The track that it was on, by its id in what was imported.
    pub track: String,
    /// The frame of the timeline that it began at.
    pub at: i64,
    /// The clip.
    pub clip: Clip,
}

/// What an import has that the model cannot hold.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Beside {
    /// The media whose files are not there.
    pub offline: Vec<Media>,
    /// The clips that were left out: those of offline media, and those that the model
    /// refused.
    pub left_out: Vec<LeftOut>,
}

/// An import, ready for the engine.
#[derive(Clone, Debug, PartialEq)]
pub struct Import {
    /// The operations of the transaction, in order: the media, each multicam clip with the
    /// groups of its linked clips, the timeline, the groups of its linked clips.
    pub ops: Vec<Op>,
    /// What the model cannot hold.
    pub beside: Beside,
    /// What was not carried: by the file into what was imported, and by the import into the
    /// project.
    pub notes: Vec<Note>,
    /// The clips that were put on the timeline: the name that each has in the transaction
    /// (`$clip1`), by the id that it has in what was imported.
    pub clips: BTreeMap<String, String>,
}

/// Why an import cannot be made.
#[derive(Debug, thiserror::Error)]
pub enum ToModelError {
    /// A thing could not be written as the model reads it, or what the project keeps of a
    /// thing is not what the model reads.
    #[error("the import cannot be written as the project reads it: {0}")]
    Json(#[from] serde_json::Error),
    /// The model refuses the timeline as a whole.
    #[error("the project does not take the timeline: {0}")]
    Refused(String),
}

/// Media of the import as the timeline names it: by a name of the transaction or the id of
/// media of the project, with what is known of it.
struct Resolved<'a> {
    /// What the clips name it by.
    id: String,
    /// What is known of it.
    candidate: &'a Candidate,
    /// The media of the timeline that it is.
    media: &'a Media,
}

/// A multicam clip of the import as its clips name it: by its name in the transaction, with
/// the rate of its frames and the tracks of each of its angles.
struct Container {
    /// Its name in the transaction: `$multicam1`.
    name: String,
    /// The rate of its frames.
    rate: Rate,
    /// The track of picture and the track of sound of each angle, by the id of the angle.
    angles: BTreeMap<String, (Option<String>, Option<String>)>,
}

/// What an import builds as it goes.
struct Builder<'a> {
    /// The timeline whose tracks are made: what is imported, or one of its multicam clips.
    timeline: &'a Timeline,
    resolved: BTreeMap<&'a str, Resolved<'a>>,
    /// A project of the media alone, to try clips and transitions on.
    scratch: Project,
    notes: Vec<Note>,
    beside: Beside,
    /// The groups of linked clips: the clips of each, by their names.
    links: BTreeMap<&'a str, Vec<String>>,
    /// How many clips, transitions and subtitles were named.
    named: [usize; 3],
    /// The CDL of each clip that has one, by the id of the clip.
    cdls: &'a BTreeMap<String, Cdl>,
    /// The clips that were put, each with its name in the transaction.
    put: BTreeMap<String, String>,
    /// The multicam clips that were added, by their ids in what is imported.
    containers: BTreeMap<&'a str, Container>,
    /// How many groups of linked clips were named, alone or not.
    groups: usize,
}

/// The import of `timeline` into a project whose media is `project`, given what was
/// `inspected` of the files that [`wanted`] asked for (see the module).
///
/// # Errors
/// What the project keeps of a thing (`native`) is not what the model reads, or the model
/// refuses the timeline as a whole (its rate, the size of its picture, the rate of its sound).
pub fn import(
    timeline: &Timeline,
    project: &[Candidate],
    inspected: &[Inspected],
) -> Result<Import, ToModelError> {
    import_graded(timeline, project, inspected, &BTreeMap::new())
}

/// [`import`], with the CDL of each clip of picture that `cdls` has one for, by the id of the
/// clip in `timeline`, put as a corrector at the head of its grade: as an EDL says the grade
/// of each of its events.
///
/// # Errors
/// As [`import`].
#[allow(
    clippy::too_many_lines,
    reason = "the media, the tracks and the links of an import, one after another"
)]
pub fn import_graded(
    timeline: &Timeline,
    project: &[Candidate],
    inspected: &[Inspected],
    cdls: &BTreeMap<String, Cdl>,
) -> Result<Import, ToModelError> {
    let mut ops = vec![];
    let mut notes = timeline.notes.clone();
    if let Some(schema) = timeline
        .native
        .as_ref()
        .and_then(|native| native.get("schema")?.as_u64())
    {
        if schema > u64::from(clavilux_model::SCHEMA) {
            notes.push(Note { kind: NoteKind::Unknown, place: Place::Timeline,
                reason: format!("This timeline was exported by a newer version (schema {schema}). Unsupported settings are omitted.") });
        }
    }
    let mut beside = Beside::default();
    let mut resolved = BTreeMap::new();
    let mut scratch = Project::new();
    // The files that were added, each once, by their paths.
    let mut added: BTreeMap<String, String> = BTreeMap::new();
    for (owner, media) in every_media(timeline) {
        let path = path_of_url(&media.path);
        let inspection = inspected
            .iter()
            .find(|file| file.path == path || same_path(&path, &file.path));
        let found = inspection.and_then(|file| file.found.as_ref());
        let matched = match_media(owner, media, project).filter(|(index, by)| {
            found.is_none()
                || *by == MatchedBy::ReelAndTimecode
                || same_path(&path, &project[*index].media.path)
        });
        let (id, candidate) = if let Some((index, by)) = matched {
            let chosen = &project[index].media;
            if !path.is_empty()
                && by != MatchedBy::ReelAndTimecode
                && !same_path(&path, &chosen.path)
            {
                notes.push(Note {
                    kind: NoteKind::Reel,
                    place: Place::Media(media.id.clone()),
                    reason: format!(
                        "{} matched by name to {} (requested path: {})",
                        media.name, chosen.path, path
                    ),
                });
            }
            (chosen.id.clone(), &project[index])
        } else if let Some(candidate) = found {
            let fresh = format!("$media{}", added.len() + 1);
            let inspected_path = inspection.map_or(path, |file| file.path.clone());
            let id = added.entry(inspected_path).or_insert(fresh).clone();
            (id, candidate)
        } else {
            notes.push(Note {
                kind: NoteKind::Offline,
                place: Place::Media(media.id.clone()),
                reason: format!(
                    "the file of {} is not there ({}): its clips are left out, as gaps",
                    media.name, media.path
                ),
            });
            beside.offline.push(Media {
                offline: true,
                ..media.clone()
            });
            continue;
        };
        let of_scratch = scratch_id(&id);
        if !scratch.media.iter().any(|m| m.id == of_scratch) {
            if id.starts_with('$') {
                ops.push(Op::AddMedia {
                    media: ModelMedia {
                        id: id.clone(),
                        ..candidate.media.clone()
                    },
                    index: None,
                });
            }
            scratch.media.push(Shared::new(ModelMedia {
                id: of_scratch,
                bin: None,
                ..candidate.media.clone()
            }));
        }
        let pictures = candidate.media.facts.video.as_ref();
        let rate = pictures
            .filter(|video| !video.still)
            .map(|video| video.rate);
        if let Some(rate) = rate.filter(|rate| *rate != owner.rate) {
            notes.push(Note {
                kind: NoteKind::Rate,
                place: Place::Media(media.id.clone()),
                reason: format!(
                    "{} is of {}/{} frames a second and the timeline of {}/{}: the rate of \
                     the timeline is kept, and each clip shows the same times of its source",
                    media.name, rate.num, rate.den, owner.rate.num, owner.rate.den
                ),
            });
        }
        resolved.insert(
            media.id.as_str(),
            Resolved {
                id,
                candidate,
                media,
            },
        );
    }
    let mut builder = Builder {
        timeline,
        resolved,
        scratch,
        notes,
        beside,
        links: BTreeMap::new(),
        named: [0; 3],
        cdls,
        put: BTreeMap::new(),
        containers: BTreeMap::new(),
        groups: 0,
    };
    // Its multicam clips first, for its clips to be cut from.
    for (number, multicam) in timeline.multicams.iter().enumerate() {
        builder.container(multicam, number, &mut ops)?;
    }
    let mut made = builder.settings();
    if timeline
        .notes
        .iter()
        .any(|note| note.reason == crate::otio::INFERRED_FORMAT)
    {
        if let Some(video) = timeline.media.iter().find_map(|media| {
            builder
                .resolved
                .get(media.id.as_str())?
                .candidate
                .media
                .facts
                .video
                .as_ref()
        }) {
            let even = |size: u32| (size.clamp(16, 16384) + 1) & !1;
            let (width, height) = (even(video.width), even(video.height));
            (made.width, made.height) = if video.rotation.rem_euclid(180) == 90 {
                (height, width)
            } else {
                (width, height)
            };
        }
    }
    let original = |track: &Track| {
        track
            .native
            .as_ref()
            .and_then(|value| value["id"].as_str())
            .map(str::to_owned)
    };
    let mut reserved: BTreeSet<String> = timeline.tracks.iter().filter_map(original).collect();
    let mut used = BTreeSet::new();
    let mut counts = [0_usize; 3];
    for track in &timeline.tracks {
        let (letter, count, kind) = match track.kind {
            TrackKind::Video => ('V', &mut counts[0], ModelTrackKind::Video),
            TrackKind::Audio => ('A', &mut counts[1], ModelTrackKind::Audio),
            TrackKind::Subtitle => ('S', &mut counts[2], ModelTrackKind::Subtitle),
        };
        *count += 1;
        let id = if let Some(id) = original(track).filter(|id| {
            !id.is_empty() && !id.starts_with('$') && !engine_made(id) && used.insert(id.clone())
        }) {
            id
        } else {
            loop {
                let id = format!("{letter}{count}");
                if reserved.insert(id.clone()) && used.insert(id.clone()) {
                    break id;
                }
                *count += 1;
            }
        };
        made.tracks
            .push(Shared::new(builder.track(track, id, kind)?));
    }
    // The model has the last word on the timeline as a whole.
    let mut tried = builder.scratch.clone();
    let whole = Op::AddTimeline {
        timeline: for_scratch(&made)?,
        index: None,
    };
    apply(&mut tried, whole).map_err(|error| ToModelError::Refused(error.to_string()))?;
    ops.push(Op::AddTimeline {
        timeline: made,
        index: None,
    });
    builder.link_ops(TIMELINE, &mut ops)?;
    Ok(Import {
        ops,
        beside: builder.beside,
        notes: builder.notes,
        clips: builder.put,
    })
}

/// Whether an id is of the shape of those that the engine makes, which it takes only where
/// it has made them: a small letter and a number.
fn engine_made(id: &str) -> bool {
    let mut letters = id.chars();
    let first = letters.next();
    let number = letters.as_str();
    first.is_some_and(|first| first.is_ascii_lowercase())
        && !number.is_empty()
        && number.bytes().all(|digit| digit.is_ascii_digit())
}

/// Write `renamed` in place of what names a node in `value`: the ids, the two ends of the
/// links, and the node that a Center follows.
fn rename(value: &mut Value, renamed: &BTreeMap<String, String>) {
    match value {
        Value::Array(items) => {
            for item in items {
                rename(item, renamed);
            }
        }
        Value::Object(fields) => {
            for (key, field) in fields.iter_mut() {
                let names = matches!(key.as_str(), "id" | "from" | "to" | "node");
                match field {
                    Value::String(id) if names => {
                        if let Some(anew) = renamed.get(id.as_str()) {
                            anew.clone_into(id);
                        }
                    }
                    field => rename(field, renamed),
                }
            }
        }
        _ => {}
    }
}

/// Give anew the ids of the nodes of a grade or of a composition, as the project writes one,
/// that are of the shape of those that an engine makes (see the module): `n12` as `in12`, or
/// with as many `i` before it as tell it from the ids that there are.
fn nodes_anew(graph: &mut Value) {
    let Some(nodes) = graph.get("nodes").and_then(Value::as_array) else {
        return;
    };
    let ids = nodes
        .iter()
        .filter_map(|node| node.get("id").and_then(Value::as_str));
    let mut taken: BTreeSet<String> = ids.clone().map(str::to_owned).collect();
    let mut renamed = BTreeMap::new();
    for id in ids.filter(|id| engine_made(id)) {
        let mut anew = format!("i{id}");
        while taken.contains(&anew) {
            anew.insert(0, 'i');
        }
        taken.insert(anew.clone());
        renamed.insert(id.to_owned(), anew);
    }
    if !renamed.is_empty() {
        rename(graph, &renamed);
    }
}

/// Put a corrector with the Primaries `primaries` at the head of `grade`, labelled `CDL`:
/// what came from the source comes from it, and it from the source.
fn corrector_first(grade: &mut Grade, primaries: Primaries) {
    let mut number = 1;
    let mut id = "cdl1".to_owned();
    while grade.nodes.iter().any(|node| node.id == id) {
        number += 1;
        id = format!("cdl{number}");
    }
    let mut node = Node::corrector(id.clone());
    "CDL".clone_into(&mut node.label);
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.primaries = primaries;
    }
    for link in &mut grade.links {
        if link.from == SOURCE && link.kind == Port::Rgb {
            id.clone_into(&mut link.from);
        }
    }
    grade.links.push(Link::rgb(SOURCE, id));
    grade.nodes.insert(0, node);
    grade.sort_links();
}

/// The id of a thing on the project that clips are tried on: a name of the transaction is no
/// id, so it is written without its `$`, after a word that no id of the engine begins with.
fn scratch_id(id: &str) -> String {
    match id.strip_prefix('$') {
        Some(name) => format!("named_{name}"),
        None => id.to_owned(),
    }
}

/// A timeline as the project that clips are tried on takes it: every name of the transaction
/// in it written as [`scratch_id`] writes it.
fn for_scratch(timeline: &ModelTimeline) -> Result<ModelTimeline, ToModelError> {
    fn renamed(value: &mut Value) {
        match value {
            Value::String(text) if text.starts_with('$') => *text = scratch_id(text),
            Value::Array(items) => {
                for item in items {
                    renamed(item);
                }
            }
            Value::Object(fields) => {
                for field in fields.values_mut() {
                    renamed(field);
                }
            }
            _ => {}
        }
    }
    let mut value = serde_json::to_value(timeline)?;
    renamed(&mut value);
    Ok(serde_json::from_value(value)?)
}

/// The first `most` characters of `text`.
fn cut_to(text: &str, most: usize) -> String {
    text.chars().take(most).collect()
}

/// The colour of a marker as the model has it: the one of `DaVinci`'s sixteen that is named
/// so, whatever the case; for the colours that OTIO alone names, the nearest of them; and
/// blue, the colour of a new marker, for anything else.
fn marker_color(name: &str) -> MarkerColor {
    let named = |color: &&MarkerColor| color.name().eq_ignore_ascii_case(name);
    if let Some(color) = MarkerColor::ALL.iter().find(named) {
        return *color;
    }
    match name.to_ascii_uppercase().as_str() {
        "ORANGE" => MarkerColor::Yellow,
        "MAGENTA" => MarkerColor::Fuchsia,
        "BLACK" => MarkerColor::Cocoa,
        "WHITE" => MarkerColor::Cream,
        _ => MarkerColor::Blue,
    }
}

/// Markers as the model keeps them, of what is exchanged of each and where the model counts
/// it (`placed`: its place and how long it lasts, in the unit of the model): in the order of
/// their places, no two at one, no more than a timeline or a clip may have, each without an
/// id, with a name and a note no longer than they may be. With them, how many were put at
/// another place than their own, and how many were left out.
fn model_markers(mut placed: Vec<(i64, i64, &Marker)>) -> (Vec<ModelMarker>, usize, usize) {
    placed.sort_by_key(|(at, ..)| *at);
    let left_out = placed.len().saturating_sub(MOST_MARKERS);
    let mut markers: Vec<ModelMarker> = Vec::with_capacity(placed.len().min(MOST_MARKERS));
    let mut moved = 0;
    for (at, length, marker) in placed.into_iter().take(MOST_MARKERS) {
        // They are in the order of their places: one at a place that is taken goes to the
        // place after the last.
        let free = markers
            .last()
            .map_or(at, |last| at.max(last.at.saturating_add(1)));
        if free != at {
            moved += 1;
        }
        markers.push(ModelMarker {
            length: length.max(0),
            color: marker_color(&marker.color),
            name: cut_to(&marker.name, LONGEST_NAME),
            note: cut_to(&marker.note, LONGEST_NOTE),
            ..ModelMarker::at("", free)
        });
    }
    (markers, moved, left_out)
}

/// A setting of the picture of a clip as the model keeps it: a number, or keys at the frames
/// of `rate` nearest their places, each going on a straight line to the next.
fn param(setting: &Keyed, rate: Rate) -> Param {
    if setting.keys.is_empty() {
        return Param::Fixed(setting.value);
    }
    let mut keys: Vec<Key> = vec![];
    for point in &setting.keys {
        let over = i128::from(point.at.ticks) * i128::from(rate.num) * 2
            + i128::from(point.at.scale) * i128::from(rate.den);
        let under = i128::from(point.at.scale.max(1)) * i128::from(rate.den) * 2;
        let frame = i64::try_from(over.div_euclid(under)).unwrap_or(i64::MAX);
        let key = Key {
            frame,
            value: point.value,
            interp: Interp::Linear,
        };
        // Of two keys that come to one frame the later is kept.
        match keys.last_mut() {
            Some(last) if last.frame >= frame => *last = key,
            _ => keys.push(key),
        }
    }
    Param::Keys(keys)
}

/// A setting of the sound of a clip as the model keeps it.
fn sound_param(setting: &Keyed) -> AudioParam {
    if setting.keys.is_empty() {
        return AudioParam::Fixed(setting.value);
    }
    let keys = setting.keys.iter().map(|point| AudioKey {
        at: point.at,
        value: point.value,
        interp: KeyInterp::Linear,
    });
    AudioParam::Keys(keys.collect())
}

impl<'a> Builder<'a> {
    /// The groups of linked clips of the timeline `timeline` (a name of the transaction) that
    /// were put, each by an operation for each of its clips after the timeline is added: a
    /// clip alone in its group is in none.
    fn link_ops(&mut self, timeline: &str, ops: &mut Vec<Op>) -> Result<(), ToModelError> {
        for clips in std::mem::take(&mut self.links).into_values() {
            self.groups += 1;
            if clips.len() < 2 {
                continue;
            }
            for clip in clips {
                ops.push(serde_json::from_value(json!({
                    "op": "set_clip",
                    "timeline": timeline,
                    "id": clip,
                    "link": format!("$link{}", self.groups),
                }))?);
            }
        }
        Ok(())
    }

    /// The multicam clip `multicam`, the `number`th of the import counted from 0, added by
    /// `ops` as a timeline of its own that is one, `$multicam1` for the first, with the groups
    /// of its linked clips; and put among those that clips are tried with. One that the model
    /// refuses is left out, which is noted, and so are its clips.
    #[allow(
        clippy::too_many_lines,
        reason = "the tracks, the angles and the trial of a multicam clip, one after another"
    )]
    fn container(
        &mut self,
        multicam: &'a Multicam,
        number: usize,
        ops: &mut Vec<Op>,
    ) -> Result<(), ToModelError> {
        let name = format!("$multicam{}", number + 1);
        let outer = self.timeline;
        let inner = &multicam.timeline;
        self.timeline = inner;
        let shown_by = if multicam.name.trim().is_empty() {
            inner.name.clone()
        } else {
            multicam.name.clone()
        };
        let mut made = ModelTimeline::new(name.clone(), shown_by, inner.rate);
        made.width = inner.width;
        made.height = inner.height;
        made.sample_rate = inner.sample_rate;
        made.start_timecode = self.start_timecode();
        // The id of the track that each track of what is imported is made as.
        let mut renamed: BTreeMap<&str, String> = BTreeMap::new();
        let mut counts = [0_usize; 2];
        for track in &inner.tracks {
            let (letter, count, kind) = match track.kind {
                TrackKind::Video => ('V', &mut counts[0], ModelTrackKind::Video),
                TrackKind::Audio => ('A', &mut counts[1], ModelTrackKind::Audio),
                TrackKind::Subtitle => continue,
            };
            *count += 1;
            let id = format!("{letter}{count}");
            renamed.insert(track.id.as_str(), id.clone());
            made.tracks.push(Shared::new(self.track(track, id, kind)?));
        }
        self.timeline = outer;
        let mut angles: Vec<ModelAngle> = vec![];
        let mut kept: BTreeMap<String, (Option<String>, Option<String>)> = BTreeMap::new();
        for (index, angle) in multicam.angles.iter().enumerate() {
            let of = |track: Option<&str>| track.and_then(|track| renamed.get(track)).cloned();
            let (video, audio) = (of(angle.video.as_deref()), of(angle.audio.as_deref()));
            if (video.is_none() && audio.is_none()) || angles.len() >= MOST_ANGLES {
                let reason = format!(
                    "the angle {} of the multicam clip {} has no track, or is one more than \
                     {MOST_ANGLES}: it is left out",
                    angle.name, multicam.name
                );
                self.notes.push(Note {
                    kind: NoteKind::Nested,
                    place: Place::Timeline,
                    reason,
                });
                continue;
            }
            let named = cut_to(angle.name.trim(), LONGEST_ANGLE_NAME);
            angles.push(ModelAngle {
                name: if named.is_empty() {
                    format!("Angle {}", index + 1)
                } else {
                    named
                },
                video: video.clone(),
                audio: audio.clone(),
            });
            kept.insert(angle.id.clone(), (video, audio));
        }
        made.multicam = Some(ModelMulticam {
            angles,
            sync: SyncBy::Timecode,
            bin: None,
        });
        // The model has the last word, and the clips of the timeline are tried with it.
        let mut tried = self.scratch.clone();
        let whole = Op::AddTimeline {
            timeline: for_scratch(&made)?,
            index: None,
        };
        if let Err(refused) = apply(&mut tried, whole) {
            self.notes.push(Note {
                kind: NoteKind::Nested,
                place: Place::Timeline,
                reason: format!(
                    "the project does not take the multicam clip {} ({refused}): it is left \
                     out, and its clips with it",
                    multicam.name
                ),
            });
            self.links.clear();
            return Ok(());
        }
        self.scratch = tried;
        ops.push(Op::AddTimeline {
            timeline: made,
            index: None,
        });
        self.link_ops(&name, ops)?;
        self.containers.insert(
            multicam.id.as_str(),
            Container {
                name,
                rate: inner.rate,
                angles: kept,
            },
        );
        Ok(())
    }

    fn note(&mut self, kind: NoteKind, track: &Track, item: &str, reason: String) {
        self.notes.push(Note {
            kind,
            place: Place::Item {
                track: track.id.clone(),
                item: item.to_owned(),
            },
            reason,
        });
    }

    /// What is noted where markers were put elsewhere or left out.
    fn note_markers(&mut self, place: &Place, moved: usize, left_out: usize) {
        if moved > 0 {
            self.notes.push(Note {
                kind: NoteKind::Marker,
                place: place.clone(),
                reason: format!(
                    "{moved} of its markers shared a place with another, and one place has one \
                     marker: each is put at the next place that is free"
                ),
            });
        }
        if left_out > 0 {
            self.notes.push(Note {
                kind: NoteKind::Marker,
                place: place.clone(),
                reason: format!(
                    "it has more than {MOST_MARKERS} markers: the last {left_out} are left out"
                ),
            });
        }
    }

    /// The markers of the timeline as the model keeps them, each at its frame.
    fn timeline_markers(&mut self) -> Vec<ModelMarker> {
        let timeline = self.timeline;
        let placed = timeline
            .markers
            .iter()
            .map(|marker| (marker.at.max(0), marker.length.max(0), marker))
            .collect();
        let (markers, moved, left_out) = model_markers(placed);
        self.note_markers(&Place::Timeline, moved, left_out);
        markers
    }

    /// The markers of a clip as the model keeps them, `model` being the clip as it is put:
    /// each at the place of its source that its frame shows, or at its frame where the clip
    /// has no source, and lasting to the place that the frame at its end shows.
    fn clip_markers(&mut self, track: &Track, clip: &Clip, model: &ModelClip) -> Vec<ModelMarker> {
        let rate = self.timeline.rate;
        let last = clip.length.saturating_sub(1).max(0);
        let place = |frame: i64| match model.source_in() {
            Some(begins) => span::source_tick(model, frame, rate, begins.scale),
            None => frame.clamp(0, last),
        };
        let mut invalid = 0;
        let placed = clip
            .markers
            .iter()
            .filter_map(|marker| {
                let at = place(marker.at);
                let end = place(marker.at.saturating_add(marker.length.max(0)));
                // One that lasts, lasts a tick at the least, whichever way the clip plays.
                let lasts = if marker.length > 0 {
                    end.saturating_sub(at).abs().max(1)
                } else {
                    0
                };
                if at < 0 || end < 0 {
                    invalid += 1;
                    return None;
                }
                Some((at.min(end), lasts, marker))
            })
            .collect();
        let (markers, moved, left_out) = model_markers(placed);
        let of = Place::Item {
            track: track.id.clone(),
            item: clip.id.clone(),
        };
        self.note_markers(&of, moved, left_out + invalid);
        markers
    }

    /// The timecode that the timeline starts at, as the model takes one: within the day, and
    /// drop-frame only at a rate that has it.
    fn start_timecode(&mut self) -> ModelTimecode {
        let timeline = self.timeline;
        let drop_frame = timeline.drop_frame && ModelTimecode::drops_at(timeline.rate);
        if timeline.drop_frame && !drop_frame {
            self.notes.push(Note {
                kind: NoteKind::Limit,
                place: Place::Timeline,
                reason: format!(
                    "the timeline is said to count drop-frame timecode, which {}/{} frames a \
                     second has not: its timecode is counted without",
                    timeline.rate.num, timeline.rate.den
                ),
            });
        }
        ModelTimecode {
            frame: 0,
            drop_frame,
        }
        .after(timeline.start, timeline.rate)
    }

    /// The timeline without its tracks: as the project keeps it, where that is carried, else
    /// with its rate, the size of its picture and the rate of its sound; starting at the
    /// timecode that is exchanged, with the markers that are.
    fn settings(&mut self) -> ModelTimeline {
        let timeline = self.timeline;
        let kept = timeline
            .native
            .as_ref()
            .and_then(|native| native.get("timeline"));
        let plain = || {
            let mut made = ModelTimeline::new(TIMELINE, timeline.name.clone(), timeline.rate);
            made.width = timeline.width;
            made.height = timeline.height;
            made.sample_rate = timeline.sample_rate;
            made
        };
        let mut made = if let Some(kept) = kept {
            let mut kept = kept.clone();
            if let Some(fields) = kept.as_object_mut() {
                fields.insert("tracks".to_owned(), json!([]));
            }
            // The nodes of its grade were named by the project that it was written from.
            if let Some(grade) = kept.get_mut("grade") {
                nodes_anew(grade);
            }
            serde_json::from_value(kept).unwrap_or_else(|_| {
                self.notes.push(Note {
                    kind: NoteKind::Unknown,
                    place: Place::Timeline,
                    reason: "Unsupported timeline settings. Using the standard timeline fields."
                        .into(),
                });
                plain()
            })
        } else {
            let mut made = ModelTimeline::new(TIMELINE, timeline.name.clone(), timeline.rate);
            made.width = timeline.width;
            made.height = timeline.height;
            made.sample_rate = timeline.sample_rate;
            made
        };
        TIMELINE.clone_into(&mut made.id);
        made.name.clone_from(&timeline.name);
        made.start_timecode = self.start_timecode();
        made.markers = self.timeline_markers();
        made
    }

    /// A timeline of the settings of this one with nothing on it, to try a thing on.
    fn trial(&self) -> ModelTimeline {
        let mut alone = ModelTimeline::new("", "trial", self.timeline.rate);
        (alone.width, alone.height) = (self.timeline.width, self.timeline.height);
        alone.sample_rate = self.timeline.sample_rate;
        alone
    }

    /// A track of the timeline, named `id`, with what of its items the model takes.
    fn track(
        &mut self,
        track: &'a Track,
        id: String,
        kind: ModelTrackKind,
    ) -> Result<ModelTrack, ToModelError> {
        let mut made = match &track.native {
            Some(native) => {
                let mut kept = native.clone();
                let on_it: &[&str] = if kind == ModelTrackKind::Subtitle {
                    &["cues"]
                } else {
                    &["clips", "transitions"]
                };
                if let Some(fields) = kept.as_object_mut() {
                    for list in on_it {
                        fields.insert((*list).to_owned(), json!([]));
                    }
                }
                serde_json::from_value(kept).unwrap_or_else(|_| {
                    self.notes.push(Note {
                        kind: NoteKind::Track,
                        place: Place::Track(track.id.clone()),
                        reason: "Unsupported track metadata. Imported the standard track fields."
                            .into(),
                    });
                    ModelTrack::new(id.clone(), kind)
                })
            }
            None => ModelTrack::new(id.clone(), kind),
        };
        made.id = id;
        made.name.clone_from(&track.name);
        made.enabled = track.enabled;
        made.locked = track.locked;
        if kind == ModelTrackKind::Subtitle {
            made.language.clone_from(&track.language);
        }
        // The name that each item was put on the track by, if it was.
        let mut placed: Vec<Option<String>> = Vec::with_capacity(track.items.len());
        for (start, item) in track.placed() {
            let name = match item {
                Item::Clip(clip) if kind == ModelTrackKind::Subtitle => {
                    self.cue(track, clip, start, &mut made)
                }
                Item::Clip(clip) => self.clip(track, clip, start, kind, &mut made)?,
                Item::Gap(_) | Item::Transition(_) => None,
            };
            placed.push(name);
        }
        for (index, item) in track.items.iter().enumerate() {
            let Item::Transition(transition) = item else {
                continue;
            };
            let side = |at: Option<usize>| at.and_then(|at| placed.get(at)?.clone());
            let sides = (side(index.checked_sub(1)), side(index.checked_add(1)));
            self.transition(track, transition, sides, &mut made)?;
        }
        Ok(made)
    }

    /// A subtitle, put on `made`: the name that it was given.
    fn cue(
        &mut self,
        track: &Track,
        clip: &Clip,
        start: i64,
        made: &mut ModelTrack,
    ) -> Option<String> {
        let text = match &clip.content {
            Content::Subtitle { text } | Content::Title { text } => text.clone(),
            _ => clip.name.clone(),
        };
        if text.trim().is_empty() {
            let reason = "a subtitle that says nothing is left out".to_owned();
            self.note(NoteKind::Subtitle, track, &clip.id, reason);
            return None;
        }
        self.named[2] += 1;
        let name = format!("$cue{}", self.named[2]);
        let mut cue = clip
            .native
            .clone()
            .and_then(|value| serde_json::from_value::<Cue>(value).ok())
            .unwrap_or_else(|| {
                if clip.native.is_some() {
                    self.note(
                        NoteKind::Subtitle,
                        track,
                        &clip.id,
                        "Unsupported subtitle metadata. Imported its text and times.".into(),
                    );
                }
                Cue {
                    id: String::new(),
                    start,
                    length: clip.length,
                    text,
                    words: Vec::new(),
                }
            });
        cue.id.clone_from(&name);
        (cue.start, cue.length) = (start, clip.length);
        made.cues.push(cue);
        Some(name)
    }

    /// A clip left out of its track, with why.
    fn leave_out(&mut self, kind: NoteKind, track: &Track, clip: &Clip, start: i64, why: String) {
        self.note(kind, track, &clip.id, why);
        self.beside.left_out.push(LeftOut {
            track: track.id.clone(),
            at: start,
            clip: clip.clone(),
        });
    }

    /// A clip, put on `made` where the model takes it: the name that it was given.
    #[allow(
        clippy::too_many_lines,
        reason = "what a clip shows, how it is kept, and whether the model takes it"
    )]
    fn clip(
        &mut self,
        track: &'a Track,
        clip: &'a Clip,
        start: i64,
        kind: ModelTrackKind,
        made: &mut ModelTrack,
    ) -> Result<Option<String>, ToModelError> {
        let rate = self.timeline.rate;
        // What it shows: its media as the timeline names it and where it begins in it, or
        // what the engine makes.
        let mut clock = rate;
        let mut edl_timing = None;
        let source = match &clip.content {
            Content::Media { media, range } => {
                let Some(resolved) = self.resolved.get(media.as_str()) else {
                    let why = "its media is offline: the clip is left out".to_owned();
                    self.leave_out(NoteKind::Offline, track, clip, start, why);
                    return Ok(None);
                };
                let facts = &resolved.candidate.media.facts;
                let pictures = facts.video.as_ref().filter(|video| !video.still);
                if let Some(video) = pictures {
                    clock = video.rate;
                }
                // The frames from the first of the file to the first of what the file that
                // is imported counts the source from.
                let theirs = resolved
                    .media
                    .start
                    .filter(|start| *start != 0)
                    .map(|frames| {
                        let source = frames_of(resolved.media, rate);
                        let scaled =
                            i128::from(frames) * i128::from(source.den) * i128::from(clock.num);
                        let divisor = i128::from(source.num.max(1)) * i128::from(clock.den.max(1));
                        i64::try_from((scaled + divisor / 2) / divisor).unwrap_or(i64::MAX)
                    });
                let ours = resolved.candidate.start.or(theirs);
                let apart = theirs
                    .zip(ours)
                    .map_or(0, |(first, other)| first.saturating_sub(other));
                let scale = facts.duration.scale;
                let within = i128::from(range.start.ticks) * i128::from(scale);
                let within = within.div_euclid(i128::from(range.start.scale.max(1)));
                let ticks = i64::try_from(within)
                    .unwrap_or(i64::MAX)
                    .saturating_add(clock.ticks_of(apart, scale));
                let mut ticks = ticks;
                if let Some((first, end, played)) = clip.edl_source {
                    use crate::timecode::Counting;
                    let counting = Counting::of(clock, first.drop_frame)
                        .or_else(|_| Counting::of(clock, false));
                    if let Ok(counting) = counting {
                        let labels = (counting.frame(first), counting.frame(end));
                        if let (Ok(a), Ok(b)) = labels {
                            ticks = clock.ticks_of(a.saturating_sub(ours.unwrap_or(0)), scale);
                            let record_base =
                                Counting::of(rate, false).map_or(1.0, |c| f64::from(c.base()));
                            let ratio = f64::from(clock.num) * f64::from(rate.den)
                                / (f64::from(clock.den) * f64::from(rate.num));
                            #[allow(
                                clippy::cast_precision_loss,
                                reason = "EDL and clip lengths in frames are bounded by the timeline"
                            )]
                            let speed = played.map_or_else(
                                || {
                                    if b > a {
                                        (b - a) as f64 / clip.length.max(1) as f64 / ratio
                                    } else {
                                        1.0
                                    }
                                },
                                |fps| fps / record_base / ratio,
                            );
                            edl_timing = Some(Timing::of_scalar(speed));
                        } else if pictures.is_some() {
                            let why = format!("source timecodes {first} to {end} are invalid at {}/{} fps: the clip is left out", clock.num, clock.den);
                            self.leave_out(NoteKind::SourceTimecode, track, clip, start, why);
                            return Ok(None);
                        }
                    }
                }
                Source::Media {
                    media: resolved.id.clone(),
                    source_in: Time { ticks, scale },
                }
            }
            Content::Title { text } | Content::Subtitle { text } => Source::Title {
                text: text.clone(),
                style: serde_json::from_value(json!({
                    "font": "", "size": 96, "color": "#ffffffff",
                    "x": 0.5, "y": 0.5, "align": "center",
                }))?,
            },
            Content::Color { rgba } => Source::Color { color: Rgba(*rgba) },
            Content::Multicam {
                multicam,
                range,
                video,
                audio,
            } => {
                // The track of the angle that it shows, or plays, of the multicam clip.
                let of_picture = kind == ModelTrackKind::Video;
                let angle = if of_picture { video } else { audio };
                let found = self.containers.get(multicam.as_str()).and_then(|made| {
                    let (picture, sound) = made.angles.get(angle.as_deref()?)?;
                    let of = if of_picture { picture } else { sound };
                    Some((made.name.clone(), made.rate, of.clone()?))
                });
                let Some((timeline, inner, angle_track)) = found else {
                    let why = "its multicam clip, or the angle that it shows, is not in the \
                               project: the clip is left out"
                        .to_owned();
                    self.leave_out(NoteKind::Nested, track, clip, start, why);
                    return Ok(None);
                };
                // In the 1024 parts of a frame of the multicam clip.
                let scale = nested_scale(inner).unwrap_or(range.start.scale);
                let within = i128::from(range.start.ticks) * i128::from(scale);
                let within = within.div_euclid(i128::from(range.start.scale.max(1)));
                Source::Nested {
                    timeline,
                    track: angle_track,
                    source_in: Time {
                        ticks: i64::try_from(within).unwrap_or(i64::MAX),
                        scale,
                    },
                }
            }
        };
        self.named[0] += 1;
        let name = format!("$clip{}", self.named[0]);
        let native = clip.native.as_ref().and_then(|value| {
            let mut written = value.clone();
            for graph in ["grade", "fusion"] {
                if let Some(graph) = written.get_mut(graph) {
                    nodes_anew(graph);
                }
            }
            serde_json::from_value::<ModelClip>(written).ok()
        });
        let kept_native = native.is_some();
        if !kept_native && clip.native.is_some() {
            self.note(NoteKind::Unknown, track, &clip.id,
                "Unsupported clip metadata. Used standard clip settings without the native grade or composition.".into());
        }
        let mut model = match native {
            Some(mut kept) => {
                let nested = matches!(source, Source::Nested { .. });
                if let (Source::Media { media, .. }, Source::Media { media: here, .. }) =
                    (&mut kept.source, &source)
                {
                    media.clone_from(here);
                }
                // A clip of a multicam clip is cut from the one that the import adds.
                if nested {
                    kept.source = source;
                }
                if kept.group.take().is_some() {
                    let why = "the group that it is graded in is of the project that it was \
                               written from: the clip is in no group"
                        .to_owned();
                    self.note(NoteKind::GroupGrade, track, &clip.id, why);
                }
                kept
            }
            None => {
                if let Some(timing) = edl_timing {
                    self.plain(
                        track,
                        &Clip {
                            timing,
                            ..clip.clone()
                        },
                        source,
                        clock,
                    )
                } else {
                    self.plain(track, clip, source, clock)
                }
            }
        };
        model.id.clone_from(&name);
        (model.start, model.length, model.link) = (start, clip.length, None);
        // The CDL that the file says of it is the first node of its grade.
        let said = self.cdls.get(&clip.id).copied();
        if let Some(said) = said.filter(|_| kind == ModelTrackKind::Video) {
            let made = cdl::to_primaries(&said);
            corrector_first(&mut model.grade, made.primaries);
            for unsaid in made.because {
                let why = format!(
                    "its CDL is not said exactly by the Primaries of the node that it is put \
                     as: {}",
                    unsaid.reason()
                );
                self.note(NoteKind::Grade, track, &clip.id, why);
            }
        }
        if kept_native {
            // Its name and its markers are as its project kept them, but for the ids of the
            // markers, which were of that project: the engine gives them new ones.
            for marker in &mut model.markers {
                marker.id.clear();
            }
        } else {
            model.name = clip
                .own_name
                .as_deref()
                .map(|own| cut_to(own, LONGEST_LABEL))
                .filter(|own| !own.is_empty());
            model.markers = self.clip_markers(track, clip, &model);
        }
        // The model says whether it takes the clip, on a track of its own.
        let mut alone = self.trial();
        alone.tracks = shared(vec![
            ModelTrack::new("", kind).with_clips(vec![model.clone()])
        ]);
        let tried = Op::AddTimeline {
            timeline: for_scratch(&alone)?,
            index: None,
        };
        if let Err(refused) = apply(&mut self.scratch.clone(), tried) {
            let outside = matches!(refused, clavilux_model::OpError::OutOfSource { .. });
            let (kind, why) = if outside {
                (
                    NoteKind::SourceTimecode,
                    format!(
                        "its source timecode lies outside its file ({refused}): the clip is \
                         left out"
                    ),
                )
            } else {
                (
                    NoteKind::Limit,
                    format!("the project does not take the clip ({refused}): it is left out"),
                )
            };
            self.leave_out(kind, track, clip, start, why);
            return Ok(None);
        }
        if let Some(link) = &clip.link {
            self.links
                .entry(link.as_str())
                .or_default()
                .push(name.clone());
        }
        made.clips.push(Shared::new(model));
        self.put.insert(clip.id.clone(), name.clone());
        Ok(Some(name))
    }

    /// A clip of `source` made of what is exchanged of it, its keys at frames of `clock`.
    fn plain(&mut self, track: &Track, clip: &Clip, source: Source, clock: Rate) -> ModelClip {
        let mut model = ModelClip::new("", source, 0, clip.length);
        model.enabled = clip.enabled;
        match &clip.timing {
            Timing::Constant(speed) => {
                if let Some(magnitude) = speed.magnitude() {
                    (model.speed, model.reverse) = (magnitude, speed.is_backward());
                }
            }
            Timing::Freeze => model.set_mapping(Some(Retime::still())),
            Timing::Variable(points) => model.set_mapping(Some(Retime {
                points: points.clone(),
            })),
        }
        if let Some(transform) = &clip.transform {
            let of = |setting: &Keyed| param(setting, clock);
            model.transform.x = of(&transform.x);
            model.transform.y = of(&transform.y);
            model.transform.scale = of(&transform.scale);
            model.transform.rotation = of(&transform.rotation);
            model.transform.opacity = of(&transform.opacity);
        }
        if let Some(crop) = &clip.crop {
            let of = |setting: &Keyed| param(setting, clock);
            model.crop.left = of(&crop.left);
            model.crop.right = of(&crop.right);
            model.crop.top = of(&crop.top);
            model.crop.bottom = of(&crop.bottom);
            model.crop.softness = of(&crop.softness);
        }
        if let Some(mode) = &clip.composite {
            let read = serde_json::from_value::<Composite>(Value::String(mode.clone()));
            if let Ok(read) = read {
                model.composite = read;
            } else {
                let why = format!("the composite mode {mode} is none of the project's");
                self.note(NoteKind::Composite, track, &clip.id, why);
            }
        }
        if let Some(level) = &clip.level {
            model.gain_db = sound_param(level);
        }
        if let Some(pan) = &clip.pan {
            model.pan = sound_param(pan);
        }
        model
    }

    /// A transition, put on `made` where its two clips are there and the model takes it.
    fn transition(
        &mut self,
        track: &Track,
        transition: &Transition,
        sides: (Option<String>, Option<String>),
        made: &mut ModelTrack,
    ) -> Result<(), ToModelError> {
        let (Some(left), Some(right)) = sides else {
            let gap = track
                .items
                .iter()
                .position(|item| matches!(item, Item::Transition(t) if t.id == transition.id))
                .is_some_and(|at| {
                    at == 0
                        || at + 1 >= track.items.len()
                        || matches!(track.items[at - 1], Item::Gap(_))
                        || matches!(track.items[at + 1], Item::Gap(_))
                });
            let why = if gap {
                "A fade at the end of a clip or next to a gap was not imported."
            } else {
                "The transition was omitted because an adjacent clip was not imported."
            }
            .to_owned();
            self.note(NoteKind::Transition, track, &transition.id, why);
            return Ok(());
        };
        let length = transition.length();
        // Where it lies about the cut, as the model has it: at the cut, to it, or about it.
        let (align, moved) = match (transition.before, transition.after) {
            (0, _) => ("start", false),
            (_, 0) => ("end", false),
            (before, after) => (
                "center",
                before != length / 2 || after != length - length / 2,
            ),
        };
        if moved {
            let why = format!(
                "the transition lies {} frames before its cut and {} after: it is put with \
                 its middle at the cut",
                transition.before, transition.after
            );
            self.note(NoteKind::Transition, track, &transition.id, why);
        }
        let kind = match (transition.kind, made.kind) {
            (_, ModelTrackKind::Audio) => "crossfade",
            (TransitionKind::DipToBlack, _) => "dip_black",
            (TransitionKind::DipToWhite, _) => "dip_white",
            _ => "dissolve",
        };
        self.named[1] += 1;
        let name = format!("$transition{}", self.named[1]);
        let native = transition
            .native
            .clone()
            .and_then(|value| serde_json::from_value::<ModelTransition>(value).ok());
        if native.is_none() && transition.native.is_some() {
            self.note(
                NoteKind::Transition,
                track,
                &transition.id,
                "Unsupported transition metadata. Imported the standard transition fields.".into(),
            );
        }
        let mut model: ModelTransition = match native {
            Some(native) => native,
            None => serde_json::from_value(json!({
                "id": "", "kind": kind, "left": "", "right": "", "length": length,
                "align": align,
            }))?,
        };
        model.id.clone_from(&name);
        (model.left, model.right) = (left.clone(), right.clone());
        // The model says whether it takes it, between its two clips alone.
        let of = |id: &str| {
            let found = made.clips.iter().find(|clip| clip.id == id);
            found.map(|clip| ModelClip::clone(clip))
        };
        let (Some(first), Some(second)) = (of(&left), of(&right)) else {
            return Ok(());
        };
        let mut alone = self.trial();
        let mut between = ModelTrack::new("", made.kind).with_clips(vec![first, second]);
        between.transitions = vec![model.clone()];
        alone.tracks = shared(vec![between]);
        let tried = Op::AddTimeline {
            timeline: for_scratch(&alone)?,
            index: None,
        };
        match apply(&mut self.scratch.clone(), tried) {
            Ok(_) => made.transitions.push(model),
            Err(refused) => {
                let why = format!(
                    "the project does not take the transition ({refused}): it is left out, \
                     and its clips meet in a cut"
                );
                self.note(NoteKind::Transition, track, &transition.id, why);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use clavilux_model::retime::SignedSpeed;

    use super::*;
    use crate::from_model;
    use crate::ir::{Gap, KeyPoint, Picture, Sound, Transform};

    const PAL: Rate = Rate { num: 25, den: 1 };

    /// The sample project of the model: ten seconds of a talk, `m1`, at 25 frames a second,
    /// its places in ticks of 15360.
    fn project() -> Project {
        let mut project = Project::sample();
        project.next_id = 5000;
        project
    }

    fn candidates(project: &Project) -> Vec<Candidate> {
        project
            .media
            .iter()
            .map(|media| Candidate::of(ModelMedia::clone(media)))
            .collect()
    }

    /// A file as `media.inspect` answers it: with no id, `seconds` long.
    fn file(path: &str, seconds: i64) -> Candidate {
        let mut media = Shared::into_inner(Project::sample().media.remove(0));
        media.id = String::new();
        media.path = path.to_owned();
        media.name = file_name(path).to_owned();
        media.facts.duration.ticks = seconds * 15360;
        Candidate::of(media)
    }

    /// Media of a file of another editor: of 25 frames a second, with sound.
    fn media(id: &str, name: &str, path: &str) -> Media {
        Media {
            video: Some(Picture {
                width: 1920,
                height: 1080,
                rate: PAL,
                still: false,
            }),
            audio: Some(Sound {
                rate: 48000,
                channels: 2,
            }),
            ..Media::named(id, name, path)
        }
    }

    /// A clip of `length` frames of `media` from its frame `from`, as it is.
    fn clip(id: &str, media: &str, from: i64, length: i64) -> Clip {
        let at = |ticks: i64| Time { ticks, scale: 25 };
        let content = Content::Media {
            media: media.to_owned(),
            range: SourceRange {
                start: at(from),
                duration: at(length),
            },
        };
        Clip::new(id, media, length, content)
    }

    fn track(id: &str, kind: TrackKind, clips: Vec<Item>) -> Track {
        Track {
            id: id.into(),
            kind,
            name: id.into(),
            enabled: true,
            locked: false,
            language: String::new(),
            items: clips,
            native: None,
        }
    }

    fn timeline(media: Vec<Media>, tracks: Vec<Track>) -> Timeline {
        Timeline {
            id: "x".into(),
            name: "Imported".into(),
            rate: PAL,
            width: 1920,
            height: 1080,
            sample_rate: 48000,
            start: 90000,
            drop_frame: false,
            tracks,
            media,
            markers: vec![],
            notes: vec![],
            native: None,
            multicams: vec![],
        }
    }

    fn boxed(clip: Clip) -> Item {
        Item::Clip(Box::new(clip))
    }

    /// The project after the import: its operations applied in their order, each name of the
    /// transaction written as an id, `$clip1` as `id_clip1`, as the engine would give it one.
    fn imported(project: &Project, import: &Import) -> Project {
        fn named(value: &mut Value) {
            match value {
                Value::String(text) if text.starts_with('$') => *text = text.replace('$', "id_"),
                Value::Array(items) => {
                    for item in items {
                        named(item);
                    }
                }
                Value::Object(fields) => {
                    for field in fields.values_mut() {
                        named(field);
                    }
                }
                _ => {}
            }
        }
        let mut ops = serde_json::to_value(&import.ops).unwrap();
        named(&mut ops);
        let ops: Vec<Op> = serde_json::from_value(ops).unwrap();
        let mut project = project.clone();
        for op in ops {
            apply(&mut project, op).unwrap();
        }
        project
    }

    fn noted(import: &Import) -> Vec<(&'static str, String)> {
        import
            .notes
            .iter()
            .map(|note| {
                let place = match &note.place {
                    Place::Timeline => "timeline".to_owned(),
                    Place::Track(track) => track.clone(),
                    Place::Item { track, item } => format!("{track}/{item}"),
                    Place::Media(media) => media.clone(),
                };
                (note.kind.name(), place)
            })
            .collect()
    }

    #[test]
    fn media_is_found_by_reel_and_timecode_then_by_name_then_by_file() {
        // Media of a card, whose timecode begins at 10:00:00:00, shown from two seconds in.
        let mut card = media("x1", "A001C003", "file:///D:/cards/A001C003.mov");
        card.reel = Some("A001".into());
        card.start = Some(900_000);
        let cut = timeline(
            vec![card.clone()],
            vec![track(
                "V1",
                TrackKind::Video,
                vec![boxed(clip("p", "x1", 50, 100))],
            )],
        );
        let by_file = file("E:/copies/a001c003.MOV", 10);
        let mut by_name = file("E:/copies/renamed.mov", 10);
        by_name.media.name = "a001c003".into();
        let mut by_reel = file("E:/copies/other.mov", 10);
        by_reel.reel = Some("a001".into());
        by_reel.start = Some(900_000);
        let found = |candidates: &[Candidate]| match_media(&cut, &card, candidates);
        let all = [by_file.clone(), by_name.clone(), by_reel.clone()];
        assert_eq!(found(&all), Some((2, MatchedBy::ReelAndTimecode)));
        // A reel whose timecode does not cover what is shown is another tape of that name.
        let mut elsewhere = by_reel.clone();
        elsewhere.start = Some(0);
        let all = [by_file.clone(), by_name.clone(), elsewhere.clone()];
        assert_eq!(found(&all), Some((1, MatchedBy::ClipName)));
        // And one whose timecode is not known is not taken by its reel alone.
        elsewhere.start = None;
        assert_eq!(
            found(&[by_file.clone(), elsewhere.clone()]),
            Some((0, MatchedBy::FileName))
        );
        assert_eq!(found(&[elsewhere]), None);
        assert_eq!(found(&[]), None);
        // Media that names nothing is found by nothing.
        let nameless = Media::named("x2", "", "");
        assert_eq!(
            match_media(&cut, &nameless, &[by_file, by_name, by_reel]),
            None
        );
    }

    #[test]
    fn source_frame_numbers_are_checked_when_the_actual_picture_rate_is_known() {
        let mut shot = clip("p1", "x1", 0, 25);
        shot.edl_source = Some((
            "00:00:00:00".parse().unwrap(),
            "00:00:00:29".parse().unwrap(),
            None,
        ));
        let cut = timeline(
            vec![media("x1", "talk.mp4", "")],
            vec![track("V1", TrackKind::Video, vec![boxed(shot)])],
        );
        let imported = import(&cut, &candidates(&project()), &[]).unwrap();
        assert_eq!(noted(&imported), [("source_timecode", "V1/p1".to_owned())]);
        assert!(imported.notes[0].reason.contains("00:00:00:29"));
        assert_eq!(imported.beside.left_out[0].clip.id, "p1");
    }

    #[test]
    fn what_the_project_has_is_matched_and_the_rest_is_to_be_inspected_once() {
        let project = project();
        let cut = timeline(
            vec![
                media("x1", "interview", "file:///Z:/elsewhere/TALK.MP4"),
                media("x2", "b roll", "file:///D:/new/b%20roll.mov"),
                media("x3", "b roll again", "D:\\new\\b roll.mov"),
                media("x4", "nowhere", ""),
            ],
            vec![],
        );
        let wanted = wanted(&cut, &candidates(&project));
        assert_eq!(
            wanted.matched,
            [Matched {
                media: "x1".into(),
                with: "m1".into(),
                by: MatchedBy::FileName
            }]
        );
        // On Windows, try the explicit path before falling back to the file of
        // the same name. The two spellings of b roll need just one inspection.
        if cfg!(windows) {
            assert_eq!(
                wanted.inspect,
                ["Z:/elsewhere/TALK.MP4", "D:/new/b roll.mov"]
            );
        } else {
            assert_eq!(wanted.inspect, ["D:/new/b roll.mov"]);
        }
        let imported = import(&cut, &candidates(&project), &[]).unwrap();
        assert_eq!(imported.notes[0].kind, NoteKind::Reel);
        assert!(imported.notes[0].reason.contains("Z:/elsewhere/TALK.MP4"));
        assert!(imported.notes[0].reason.contains(&project.media[0].path));
    }

    #[test]
    fn a_timeline_of_the_studio_is_added_as_it_was() {
        let project = from_model::tests::cut();
        let exchanged = from_model::timeline(&project, "t1").unwrap();
        let import = import(&exchanged, &candidates(&project), &[]).unwrap();
        // Its media is the project's: the timeline alone is added.
        let [Op::AddTimeline {
            timeline: added,
            index: None,
        }] = import.ops.as_slice()
        else {
            panic!("one operation: {:?}", import.ops);
        };
        assert_eq!(
            (added.id.as_str(), added.name.as_str()),
            (TIMELINE, "Timeline 1")
        );
        let was = &project.timelines[0];
        let now = imported(&project, &import);
        let [_, again] = now.timelines.as_slice() else {
            panic!("two timelines");
        };
        assert_eq!(again.tracks.len(), was.tracks.len());
        for (track, of_old) in again.tracks.iter().zip(&was.tracks) {
            assert_eq!((&track.id, track.kind), (&of_old.id, of_old.kind));
            assert_eq!(track.clips.len(), of_old.clips.len());
            for (clip, old) in track.clips.iter().zip(&of_old.clips) {
                let mut same = clip.clone();
                same.id.clone_from(&old.id);
                assert_eq!(&same, old);
            }
            let cut = |x: &ModelTransition| (x.kind, x.length, x.align);
            let transitions: Vec<_> = track.transitions.iter().map(cut).collect();
            assert_eq!(
                transitions,
                of_old.transitions.iter().map(cut).collect::<Vec<_>>()
            );
            let said = |q: &Cue| (q.start, q.length, q.text.clone());
            let cues: Vec<_> = track.cues.iter().map(said).collect();
            assert_eq!(cues, of_old.cues.iter().map(said).collect::<Vec<_>>());
            assert_eq!(track.language, of_old.language);
        }
        // Nothing is beside it, and nothing is noted but what the timeline was exchanged
        // without.
        assert_eq!(import.beside, Beside::default());
        assert_eq!(noted(&import), [("title_style", "V1/c3".to_owned())]);
    }

    /// A cut of another editor: a clip of a new file with a name, a marker and its sound, a
    /// dissolve into a clip of the talk, a clip of a file that is gone, a clip from beyond
    /// the end of its file, and a title.
    fn foreign() -> Timeline {
        let mut new = media("a", "b roll", "file:///D:/new/b%20roll.mov");
        // The file that is imported says that its source begins at 01:00:00:00.
        new.start = Some(90000);
        let gone = media("b", "lost", "file:///D:/gone/lost.mov");
        let talk = media("c", "TALK.mp4", "");
        let mut first = clip("p1", "a", 25, 50);
        first.own_name = Some("Opening".into());
        first.name = "Opening".into();
        first.link = Some("L".into());
        first.markers = vec![Marker {
            at: 10,
            length: 0,
            color: "BLUE".into(),
            name: "Look".into(),
            note: String::new(),
        }];
        first.transform = Some(Transform {
            x: Keyed {
                value: 0.0,
                keys: vec![
                    KeyPoint {
                        at: Time { ticks: 1, scale: 1 },
                        value: 0.0,
                    },
                    KeyPoint {
                        at: Time { ticks: 3, scale: 1 },
                        value: 0.5,
                    },
                ],
            },
            y: Keyed::fixed(0.0),
            scale: Keyed::fixed(1.25),
            rotation: Keyed::fixed(0.0),
            opacity: Keyed::fixed(1.0),
        });
        first.composite = Some("screen".into());
        let dissolve = Item::Transition(Transition {
            id: "x".into(),
            kind: TransitionKind::Dissolve,
            before: 5,
            after: 5,
            native: None,
        });
        let mut fast = clip("p2", "c", 100, 40);
        fast.timing = Timing::Constant(SignedSpeed { num: 2, den: 1 });
        let title = Clip::new("t1", "Fin", 20, Content::Title { text: "Fin".into() });
        let picture = vec![
            boxed(first),
            dissolve,
            boxed(fast),
            boxed(clip("p3", "b", 0, 30)),
            boxed(clip("p4", "a", 600, 30)),
            boxed(title),
        ];
        let mut sound = clip("s1", "a", 25, 50);
        sound.link = Some("L".into());
        sound.level = Some(Keyed::fixed(-6.0));
        let mut cut = timeline(
            vec![new, gone, talk],
            vec![
                track("V1", TrackKind::Video, picture),
                track(
                    "A7",
                    TrackKind::Audio,
                    vec![Item::Gap(Gap { length: 0 }), boxed(sound)],
                ),
            ],
        );
        cut.markers = vec![Marker {
            at: 60,
            length: 0,
            color: "RED".into(),
            name: "Check".into(),
            note: String::new(),
        }];
        cut
    }

    #[test]
    #[allow(clippy::too_many_lines)]
    fn a_cut_of_another_editor_is_added_with_its_new_media_in_one_transaction() {
        let project = project();
        let cut = foreign();
        let asked = wanted(&cut, &candidates(&project));
        assert_eq!(asked.matched.len(), 1);
        assert_eq!(asked.inspect, ["D:/new/b roll.mov", "D:/gone/lost.mov"]);
        let inspected = [
            Inspected {
                path: "D:/new/b roll.mov".into(),
                found: Some(file("D:/new/b roll.mov", 20)),
            },
            Inspected {
                path: "D:/gone/lost.mov".into(),
                found: None,
            },
        ];
        let import = import(&cut, &candidates(&project), &inspected).unwrap();
        // The new file, the timeline, and the two clips of one source in their group.
        let written = serde_json::to_value(&import.ops).unwrap();
        let ops: Vec<_> = written
            .as_array()
            .unwrap()
            .iter()
            .map(|op| &op["op"])
            .collect();
        assert_eq!(ops, ["add_media", "add_timeline", "set_clip", "set_clip"]);
        assert_eq!(written[0]["media"]["id"], "$media1");
        assert_eq!(written[0]["media"]["path"], "D:/new/b roll.mov");
        assert_eq!(
            written[2],
            json!({ "op": "set_clip", "timeline": "$timeline", "id": "$clip1", "link": "$link1" })
        );
        assert_eq!(written[3]["id"], "$clip5");
        assert_eq!(written[3]["link"], "$link1");
        let added = &written[1]["timeline"];
        assert_eq!(added["id"], "$timeline");
        assert_eq!(added["name"], "Imported");
        let tracks: Vec<_> = added["tracks"].as_array().unwrap().iter().collect();
        assert_eq!(
            (&tracks[0]["id"], &tracks[1]["id"]),
            (&json!("V1"), &json!("A1"))
        );
        // The clip of the new file: a second into it, since its source and the file both
        // begin at the timecode that the imported file names.
        let clips = tracks[0]["clips"].as_array().unwrap();
        let places: Vec<_> = clips
            .iter()
            .map(|clip| {
                (
                    clip["id"].as_str().unwrap(),
                    clip["start"].as_i64().unwrap(),
                )
            })
            .collect();
        assert_eq!(places, [("$clip1", 0), ("$clip2", 50), ("$clip4", 150)]);
        assert_eq!(
            clips[0]["source"],
            json!({ "kind": "media", "media": "$media1", "in": { "ticks": 15360, "scale": 15360 } })
        );
        assert_eq!(clips[0]["composite"], "screen");
        assert_eq!(clips[0]["transform"]["scale"], 1.25);
        // Its keys, at one second and three of its source, are at frames 25 and 75.
        assert_eq!(
            clips[0]["transform"]["x"],
            json!({ "keys": [
                { "frame": 25, "value": 0.0, "interp": "linear" },
                { "frame": 75, "value": 0.5, "interp": "linear" },
            ] })
        );
        // The clip of the talk is of the media that the project has, found by its name.
        assert_eq!(clips[1]["source"]["media"], "m1");
        assert_eq!(clips[1]["source"]["in"]["ticks"], 61440);
        assert_eq!(clips[1]["speed"], json!({ "num": 2, "den": 1 }));
        assert_eq!(clips[2]["source"]["kind"], "title");
        assert_eq!(
            tracks[0]["transitions"],
            json!([{
                "id": "$transition1", "kind": "dissolve", "left": "$clip1", "right": "$clip2",
                "length": 10, "align": "center",
                "fade_in_level_db": added["tracks"][0]["transitions"][0]["fade_in_level_db"],
                "fade_out_level_db": added["tracks"][0]["transitions"][0]["fade_out_level_db"],
            }])
        );
        assert_eq!(tracks[1]["clips"][0]["gain_db"], -6.0);
        // The timeline starts at the timecode of the file and has its marker; the first clip
        // has its name and its marker, at the place of its source that its frame 10 shows: a
        // second into the file, where the clip begins, and ten frames.
        assert_eq!(
            added["start_timecode"],
            json!({ "frame": 90000, "drop_frame": false })
        );
        assert_eq!(
            added["markers"],
            json!([{
                "id": "", "at": 60, "length": 0, "color": "red", "name": "Check", "note": "",
            }])
        );
        assert_eq!(clips[0]["name"], "Opening");
        assert_eq!(
            clips[0]["markers"],
            json!([{
                "id": "", "at": 21504, "length": 0, "color": "blue", "name": "Look", "note": "",
            }])
        );
        assert_eq!(clips[1].get("name"), None);
        // What the model cannot hold is beside it.
        let beside = &import.beside;
        let offline: Vec<_> = beside
            .offline
            .iter()
            .map(|m| (m.id.as_str(), m.offline))
            .collect();
        assert_eq!(offline, [("b", true)]);
        let left_out: Vec<_> = beside
            .left_out
            .iter()
            .map(|left| (left.track.as_str(), left.at, left.clip.id.as_str()))
            .collect();
        assert_eq!(left_out, [("V1", 90, "p3"), ("V1", 120, "p4")]);
        assert_eq!(
            noted(&import),
            [
                ("offline", "b".to_owned()),
                ("offline", "V1/p3".to_owned()),
                ("source_timecode", "V1/p4".to_owned()),
            ]
        );
        // And the engine takes it: the project then has the file and the timeline.
        let now = imported(&project, &import);
        assert_eq!(now.media.len(), 2);
        assert_eq!(now.media[1].id, "id_media1");
        let added = &now.timelines[1];
        assert_eq!(added.tracks[0].clips.len(), 3);
        // Its markers were given ids, and that of the clip is shown at its frame.
        assert_eq!(
            (added.start_timecode.frame, added.markers.len()),
            (90000, 1)
        );
        assert!(added.markers[0].id.starts_with('r'));
        let shown = added.tracks[0].clips[0].markers_shown(PAL);
        assert_eq!(shown.len(), 1);
        assert_eq!(shown[0].0, 10);
        let linked = |clip: &ModelClip| clip.link.clone();
        assert_eq!(
            linked(&added.tracks[0].clips[0]),
            Some("id_link1".to_owned())
        );
        assert_eq!(
            linked(&added.tracks[1].clips[0]),
            Some("id_link1".to_owned())
        );
        assert_eq!(linked(&added.tracks[0].clips[1]), None);
    }

    #[test]
    fn the_timecode_of_the_file_says_where_a_clip_begins_where_it_is_known() {
        let project = project();
        let cut = foreign();
        // The file itself begins at 00:59:59:00: a second before what the imported file said.
        let mut found = file("D:/new/b roll.mov", 20);
        found.start = Some(90000 - 25);
        let inspected = [Inspected {
            path: "D:/new/b roll.mov".into(),
            found: Some(found),
        }];
        let import = import(&cut, &candidates(&project), &inspected).unwrap();
        let written = serde_json::to_value(&import.ops).unwrap();
        let first = &written[1]["timeline"]["tracks"][0]["clips"][0];
        assert_eq!(first["source"]["in"]["ticks"], 2 * 15360);
    }

    #[test]
    fn media_of_another_rate_is_noted_and_the_rate_of_the_timeline_is_kept() {
        let project = project();
        let mut cut = foreign();
        cut.rate = Rate { num: 30, den: 1 };
        cut.tracks.truncate(1);
        cut.tracks[0].items.truncate(1);
        let inspected = [Inspected {
            path: "D:/new/b roll.mov".into(),
            found: Some(file("D:/new/b roll.mov", 20)),
        }];
        let import = import(&cut, &candidates(&project), &inspected).unwrap();
        let rates: Vec<_> = import
            .notes
            .iter()
            .filter(|note| note.kind == NoteKind::Rate)
            .map(|note| note.place.clone())
            .collect();
        assert_eq!(rates, [Place::Media("a".into()), Place::Media("c".into())]);
        assert!(import.notes[0]
            .reason
            .contains("the rate of the timeline is kept"));
        let now = imported(&project, &import);
        assert_eq!(now.timelines[1].rate, Rate { num: 30, den: 1 });
        // 50 frames of 30 a second, from one second into the file.
        let clip = &now.timelines[1].tracks[0].clips[0];
        assert_eq!((clip.length, clip.source_in().unwrap().ticks), (50, 15360));
    }

    #[test]
    fn what_the_model_refuses_is_left_out_with_its_reason() {
        let project = project();
        // A dissolve at the very end of the talk, which has no more to show beyond the cut;
        // a clip a thousand times as fast; and a title on a track of sound.
        let mut racing = clip("p3", "c", 0, 1);
        racing.timing = Timing::Constant(SignedSpeed { num: 1000, den: 1 });
        let dissolve = Item::Transition(Transition {
            id: "x".into(),
            kind: TransitionKind::Dissolve,
            before: 5,
            after: 5,
            native: None,
        });
        let picture = vec![
            boxed(clip("p1", "c", 200, 50)),
            dissolve,
            boxed(clip("p2", "c", 0, 50)),
            boxed(racing),
        ];
        let title = Clip::new("t1", "Fin", 20, Content::Title { text: "Fin".into() });
        let cut = timeline(
            vec![media("c", "talk.mp4", "")],
            vec![
                track("V1", TrackKind::Video, picture),
                track("A1", TrackKind::Audio, vec![boxed(title)]),
            ],
        );
        let import = import(&cut, &candidates(&project), &[]).unwrap();
        assert_eq!(
            noted(&import),
            [
                ("limit", "V1/p3".to_owned()),
                ("transition", "V1/x".to_owned()),
                ("limit", "A1/t1".to_owned()),
            ]
        );
        assert!(import.notes[1].reason.contains("its clips meet in a cut"));
        let now = imported(&project, &import);
        let added = &now.timelines[1];
        assert_eq!(added.tracks[0].clips.len(), 2);
        assert_eq!(added.tracks[0].transitions, Vec::<ModelTransition>::new());
        assert_eq!(added.tracks[1].clips, Vec::<Shared<ModelClip>>::new());
        // A timeline that the model does not take at all is refused whole.
        let mut odd = cut;
        odd.width = 1921;
        assert!(matches!(
            super::import(&odd, &candidates(&project), &[]),
            Err(ToModelError::Refused(_))
        ));
    }

    /// A grade of one corrector, `id`, between the source and the output.
    fn graded(id: &str) -> Grade {
        let mut grade = Grade {
            nodes: vec![Node::corrector(id)],
            links: vec![
                Link::rgb(SOURCE, id),
                Link::rgb(id, clavilux_model::grade::OUTPUT),
            ],
        };
        grade.sort_links();
        grade
    }

    #[test]
    fn the_ids_of_the_nodes_of_another_project_are_given_anew() {
        assert!(engine_made("n12") && engine_made("r7") && engine_made("z0"));
        for kept in ["in12", "MediaIn1", "n", "12", "source", "n1a", ""] {
            assert!(!engine_made(kept), "{kept}");
        }
        // A grade as the project writes it, with a node that is named as the engine names
        // one, a node that is not, and one that a Center follows.
        let mut graph = json!({
            "nodes": [
                { "id": "n12", "label": "n12", "center": { "node": "n13", "output": "center" } },
                { "id": "n13" },
                { "id": "in13" },
                { "id": "Look" },
            ],
            "links": [
                { "from": "source", "to": "n12" },
                { "from": "n12", "to": "n13" },
                { "from": "n13", "to": "in13" },
                { "from": "in13", "to": "Look" },
                { "from": "Look", "to": "output" },
            ],
        });
        nodes_anew(&mut graph);
        assert_eq!(
            graph,
            json!({
                "nodes": [
                    { "id": "in12", "label": "n12", "center": { "node": "iin13", "output": "center" } },
                    { "id": "iin13" },
                    { "id": "in13" },
                    { "id": "Look" },
                ],
                "links": [
                    { "from": "source", "to": "in12" },
                    { "from": "in12", "to": "iin13" },
                    { "from": "iin13", "to": "in13" },
                    { "from": "in13", "to": "Look" },
                    { "from": "Look", "to": "output" },
                ],
            })
        );
        // A timeline of a project whose counter is at 100, with a graded clip and a grade of
        // its own, is taken by a project whose counter is behind it, and by one ahead.
        let mut source = from_model::tests::cut();
        source.next_id = 100;
        source.timelines[0].tracks[0].clips[0].grade = graded("n12");
        source.timelines[0].grade = graded("n40");
        let exchanged = from_model::timeline(&source, "t1").unwrap();
        for next_id in [3, 1_000_000] {
            let mut target = Project::sample();
            target.next_id = next_id;
            let import = import(&exchanged, &candidates(&target), &[]).unwrap();
            assert_eq!(import.beside, Beside::default(), "{next_id}");
            let now = imported(&target, &import);
            let added = now.timelines.last().unwrap();
            let clip = &added.tracks[0].clips[0];
            assert_eq!(clip.grade, graded("in12"), "{next_id}");
            assert!(clip.grade.is_complete());
            assert_eq!(added.grade, graded("in40"), "{next_id}");
            // Every clip of the timeline was put, and is named.
            assert_eq!(import.clips.len(), 8, "{next_id}");
            assert_eq!(import.clips["c1"], "$clip1");
        }
    }

    #[test]
    fn the_cdl_of_a_clip_is_the_first_node_of_its_grade() {
        let project = project();
        let cut = timeline(
            vec![media("c", "talk.mp4", "")],
            vec![
                track(
                    "V1",
                    TrackKind::Video,
                    vec![
                        boxed(clip("p1", "c", 0, 50)),
                        boxed(clip("p2", "c", 50, 50)),
                    ],
                ),
                track("A1", TrackKind::Audio, vec![boxed(clip("s1", "c", 0, 50))]),
            ],
        );
        let warm = Cdl {
            slope: [1.25, 1.0, 1.0],
            offset: [0.0, 0.0, -0.1],
            ..Cdl::IDENTITY
        };
        // One that the Primaries do not say exactly, and one of a clip of sound.
        let below = Cdl {
            slope: [0.5, 1.0, 1.0],
            offset: [-0.6, 0.0, 0.0],
            power: [2.0, 1.0, 1.0],
            saturation: 1.0,
        };
        let cdls: BTreeMap<String, Cdl> = [("p1", warm), ("p2", below), ("s1", warm)]
            .into_iter()
            .map(|(clip, cdl)| (clip.to_owned(), cdl))
            .collect();
        let import = import_graded(&cut, &candidates(&project), &[], &cdls).unwrap();
        let named: Vec<_> = import.clips.iter().collect();
        assert_eq!(
            named,
            [
                (&"p1".to_owned(), &"$clip1".to_owned()),
                (&"p2".to_owned(), &"$clip2".to_owned()),
                (&"s1".to_owned(), &"$clip3".to_owned()),
            ]
        );
        assert_eq!(noted(&import), [("grade", "V1/p2".to_owned())]);
        assert!(import.notes[0].reason.contains("after its Gamma"));
        let now = imported(&project, &import);
        let added = now.timelines.last().unwrap();
        let first = &added.tracks[0].clips[0];
        let [node] = first.grade.nodes.as_slice() else {
            panic!("one node: {:?}", first.grade);
        };
        assert_eq!((node.id.as_str(), node.label.as_str()), ("cdl1", "CDL"));
        assert!(first.grade.is_complete());
        let primaries = &node.as_corrector().unwrap().primaries;
        assert_eq!(primaries.gain.r, Param::Fixed(1.25));
        assert_eq!(primaries.offset.b, Param::Fixed(15.0));
        assert_eq!(primaries.lum_mix, Param::Fixed(0.0));
        // The Primaries are the CDL again.
        let back = cdl::from_primaries(primaries, 0.0, &cdl::Working::default());
        assert_eq!(back.fit, cdl::Fit::Exact);
        // A clip of sound has no grade to put it in.
        assert_eq!(added.tracks[1].clips[0].grade.nodes.len(), 0);
        // Before the nodes that a grade has: what came from the source comes from it.
        let mut grade = graded("n1");
        corrector_first(&mut grade, Primaries::default());
        let ids: Vec<_> = grade.nodes.iter().map(|node| node.id.as_str()).collect();
        assert_eq!(ids, ["cdl1", "n1"]);
        assert!(grade.links.contains(&Link::rgb("cdl1", "n1")));
        assert!(grade.links.contains(&Link::rgb(SOURCE, "cdl1")));
        assert!(grade.is_complete());
    }
}

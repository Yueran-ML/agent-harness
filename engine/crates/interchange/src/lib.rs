//! A project of the studio carried to other editors and back: the timelines of `DaVinci Resolve`,
//! Final Cut Pro and Premiere are read and written as the files that those editors exchange
//! (Reference Manual of Resolve 20, pp. 4090–4100 for what it writes and pp. 1130–1206 for what
//! it reads), with no other program and no library of theirs.
//!
//! Nothing here changes a project, draws a picture or reads media: a timeline of the model goes
//! in and the text of a file comes out, with a list of what the file could not carry.
//!
//! - [`timecode`]: the frames of a rate numbered as hours, minutes, seconds and frames, non-drop
//!   and drop-frame.
//! - [`ir`]: what is exchanged, between the model and the files, and [`from_model`], which makes
//!   it of a timeline of a project and tells what the project has beyond it.
//! - [`to_model`]: what is exchanged made into the operations of an import, one transaction of
//!   the engine, with what the project has no field for yet beside them.
//! - [`otio`]: a timeline written as `OpenTimelineIO` JSON, with everything that the project
//!   keeps of it in its metadata.
//! - [`edl`]: a track of picture written as a CMX 3600 EDL.
//! - [`fcpxml`]: a timeline written as the XML of Final Cut Pro, its first track of picture as
//!   the primary storyline and every other track connected to it, and read from it.
//! - [`cdl`]: the Primaries of a corrector as an ASC CDL, exactly where they are one and fitted
//!   where they are not, and the files and the comments of an EDL that carry a CDL.

pub mod cdl;
pub mod edl;
pub mod fcpxml;
pub mod from_model;
pub mod ir;
pub mod otio;
pub mod timecode;
pub mod to_model;
mod xml;

/// The text of a file that a timeline was written as, and what the file does not carry of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exported {
    /// The text of the file.
    pub text: String,
    /// What the timeline has that the file does not carry: beside the notes of the timeline
    /// itself ([`ir::Timeline::notes`]), which tell what the project has beyond the timeline.
    pub notes: Vec<ir::Note>,
}

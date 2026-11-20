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

pub mod from_model;
pub mod ir;
pub mod timecode;

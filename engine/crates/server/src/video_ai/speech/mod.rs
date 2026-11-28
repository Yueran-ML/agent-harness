//! Speech and text (video spec §12): the transcripts of media and of timelines, the speakers, the
//! subtitles made from the sound, and the editing of a timeline by its text. A parent of the
//! modules of later work packages, which holds their `pub mod` lines only.

pub mod speakers;
pub mod subtitles;
pub mod text_edit;
pub mod transcribe;

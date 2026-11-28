//! The algorithms of speech and of text that are not models (§12 of the video AI spec):
//! transcripts assembled, subtitles broken from them and read and written as text, the matching
//! of `IntelliScript`, the cuts of text-based editing, and the plans of Remove Silence and of
//! the checkerboard. Each module is written whole by the work package that its own text names.

pub mod assemble;
pub mod captions;
pub mod script;
pub mod silence;
pub mod textcut;

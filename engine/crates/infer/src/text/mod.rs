//! The text of the speech models (§8.3 of the video AI spec): the byte-level BPE vocabularies of
//! Whisper and of Qwen3, written by hand (D12: no `tokenizers`, no `fancy-regex`).
//!
//! - [`bpe`]: a vocabulary read from its files, the text of ids, the ids of a piece of text
//!   already split by the caller's own splitter, and which characters are written without
//!   spaces between them.

pub mod bpe;

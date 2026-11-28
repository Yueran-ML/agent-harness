//! The analyses of video in the project's pixel store (video spec §5, D6): transcripts, voice
//! prints, faces and beats, each a JSON document named in the project by its digest (64
//! lowercase hexadecimal digits), so that undo, redo and the garbage of the store keep them as
//! they keep the analyses of photos.
//!
//! An analysis is the compact JSON of its type (`serde_json::to_vec` of the struct, its fields in
//! their order, no spaces), put with `columbina_pixels::Store::put_analysis`, which names it by
//! the SHA-256 of those bytes: the same analysis made twice is one file. A reader of one format
//! refuses another `kind` or `version` ([`get_of`]).

#![allow(
    dead_code,
    reason = "the kinds of video AI of the next waves put and read their analyses"
)]

use std::sync::Arc;

use columbina_pixels::{Digest, PixelsError, Store};
use serde::de::DeserializeOwned;
use serde::Serialize;
use serde_json::{json, Value};

use crate::rpc::{self, Fault};

/// A typed analysis put in the pixel store; its digest.
///
/// # Errors
/// It cannot be written as JSON (`-32002`, `analysis_format`), or the store cannot write its
/// file (`-32002`).
pub fn put<T: Serialize>(pixels: &Store, value: &T) -> Result<String, Fault> {
    let json = serde_json::to_vec(value).map_err(|error| {
        Fault::new(
            rpc::CANNOT_READ,
            format!("an analysis cannot be written as JSON: {error}"),
        )
        .with_data(json!({ "reason": "analysis_format" }))
    })?;
    pixels
        .put_analysis(&json)
        .map(|digest| digest.hex())
        .map_err(|error| fault_of(&error))
}

/// The analysis named `digest`, read as a `T`.
///
/// # Errors
/// `digest` is not 64 lowercase hexadecimal digits (`-32602`, `digest`); the store has no such
/// analysis (`-32602`, `missing_analysis`); its file cannot be read (`-32002`); it is not a `T`
/// (`-32002`, `analysis_format`).
pub fn get<T: DeserializeOwned>(pixels: &Store, digest: &str) -> Result<T, Fault> {
    let bytes = read(pixels, digest)?;
    serde_json::from_slice(&bytes).map_err(|error| unlike(digest, &error.to_string()))
}

/// As [`get`], an analysis of `kind` (its field `kind`) of `version` (its field `version`): one of
/// another is refused, as a reader of one format refuses another (§5).
///
/// # Errors
/// As [`get`]; of another kind or version (`-32002`, `analysis_version`).
pub fn get_of<T: DeserializeOwned>(
    pixels: &Store,
    digest: &str,
    kind: &str,
    version: u32,
) -> Result<T, Fault> {
    let bytes = read(pixels, digest)?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|error| unlike(digest, &error.to_string()))?;
    let said_kind = value.get("kind").and_then(Value::as_str);
    let said_version = value.get("version").and_then(Value::as_u64);
    if said_kind != Some(kind) || said_version != Some(u64::from(version)) {
        return Err(Fault::new(
            rpc::CANNOT_READ,
            format!("the analysis {digest} is not one of {kind} of version {version}"),
        )
        .with_data(json!({
            "reason": "analysis_version",
            "kind": said_kind,
            "version": said_version,
        })));
    }
    serde_json::from_value(value).map_err(|error| unlike(digest, &error.to_string()))
}

/// The bytes of the analysis named `digest`.
fn read(pixels: &Store, digest: &str) -> Result<Arc<Vec<u8>>, Fault> {
    let named = Digest::parse(digest).ok_or_else(|| {
        Fault::params(format!(
            "{digest} is not the digest of an analysis: 64 lowercase hexadecimal digits"
        ))
        .with_data(json!({ "reason": "digest" }))
    })?;
    pixels.analysis(&named).map_err(|error| fault_of(&error))
}

/// An analysis that is not what it was read as.
fn unlike(digest: &str, message: &str) -> Fault {
    Fault::new(
        rpc::CANNOT_READ,
        format!("the analysis {digest} is not what it was read as: {message}"),
    )
    .with_data(json!({ "reason": "analysis_format" }))
}

/// What the pixel store could not do, as the protocol refuses it.
fn fault_of(error: &PixelsError) -> Fault {
    match error {
        PixelsError::Missing(digest) => Fault::params(format!(
            "the pixel store has no analysis {}",
            digest.hex()
        ))
        .with_data(json!({ "reason": "missing_analysis", "digest": digest.hex() })),
        PixelsError::Format(message) => {
            Fault::new(rpc::CANNOT_READ, message.clone())
                .with_data(json!({ "reason": "analysis_format" }))
        }
        PixelsError::Io(_) | PixelsError::Corrupt(_) | PixelsError::Outside => {
            Fault::new(rpc::CANNOT_READ, error.to_string())
        }
    }
}

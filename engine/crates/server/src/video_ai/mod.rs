//! Video AI (video spec): the Neural Engine features of Resolve on the video side, on the runtime
//! of models, the registry, the downloads and the pixel store that the photo round built.
//!
//! - The framework: the jobs (`jobs`), the parts of the engine that they and the draw paths hold
//!   and the hooks that reach them (`parts`), the fill of what the project asks (`fill`), the
//!   derived cache (`store`) and the frames and sound given to models (`media_io`).
//! - The seams of models in the paths that draw (`draw`, `made`, `planes`).
//! - The features, each a module of a later work package (video spec §7.9): speech and text
//!   (`speech`), the analysis of edits (`edit`), the regions of pictures (`region`) and sound by
//!   models (`sound`).
//!
//! Here: the methods of all of them, routed to the module of each ([`is_method`], [`call`]); the
//! check of what a transaction names of Super Scale's files ([`check_transaction`]); and the
//! operations that change nothing that is drawn or heard ([`unseen`]).

pub mod draw;
pub mod edit;
pub mod fill;
pub mod jobs;
pub mod made;
pub mod media_io;
pub mod parts;
pub mod planes;
pub mod region;
pub mod sound;
pub mod speech;
pub mod store;

use std::ffi::OsStr;
use std::path::Path;

use columbina_model::{Change, Op, OpError, TransactionError};
use serde_json::value::RawValue;

pub use parts::{Hooks, VideoParts};

use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};

/// Whether `method` is one of video AI's (video spec §19): of the jobs, of the derived cache, or
/// of a feature.
pub fn is_method(method: &str) -> bool {
    jobs::calls::is_method(method)
        || store::calls::is_method(method)
        || speech::transcribe::is_method(method)
        || speech::speakers::is_method(method)
        || speech::subtitles::is_method(method)
        || speech::text_edit::is_method(method)
        || edit::scenes::is_method(method)
        || edit::people::is_method(method)
        || edit::bins::is_method(method)
        || made::ultra_nr::is_method(method)
        || region::face::is_method(method)
        || sound::dialogue::is_method(method)
}

/// A method of video AI, by the module whose it is.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if jobs::calls::is_method(method) {
        jobs::calls::call(engine, connection, kind, id, method, params).await
    } else if store::calls::is_method(method) {
        store::calls::call(engine, connection, kind, id, method, params).await
    } else if speech::transcribe::is_method(method) {
        speech::transcribe::call(engine, connection, kind, id, method, params).await
    } else if speech::speakers::is_method(method) {
        speech::speakers::call(engine, connection, kind, id, method, params).await
    } else if speech::subtitles::is_method(method) {
        speech::subtitles::call(engine, connection, kind, id, method, params).await
    } else if speech::text_edit::is_method(method) {
        speech::text_edit::call(engine, connection, kind, id, method, params).await
    } else if edit::scenes::is_method(method) {
        edit::scenes::call(engine, connection, kind, id, method, params).await
    } else if edit::people::is_method(method) {
        edit::people::call(engine, connection, kind, id, method, params).await
    } else if edit::bins::is_method(method) {
        edit::bins::call(engine, connection, kind, id, method, params).await
    } else if made::ultra_nr::is_method(method) {
        made::ultra_nr::call(engine, connection, kind, id, method, params).await
    } else if region::face::is_method(method) {
        region::face::call(engine, connection, kind, id, method, params).await
    } else if sound::dialogue::is_method(method) {
        sound::dialogue::call(engine, connection, kind, id, method, params).await
    } else {
        Err(Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!("there is no method {method}"),
        )
        .into())
    }
}

/// Whether `op` changes nothing that is drawn or heard (video spec §7.5), so that a revision of
/// such operations alone does not end the drag of a window on the Color page: what media holds of
/// its transcript, its people, its sound class or its beats; what the project holds of its
/// speakers, voices, people, faces, subtitle settings, Speaker Detection and automatic smart bins;
/// a speaker or a person named; a smart bin added, taken away or set. Super Scale and the file
/// that it made, and the project's frame interpolation and Super Scale of output, are drawn.
pub fn unseen(op: &Op) -> bool {
    match op {
        Op::SetMediaAi {
            super_scale,
            scaled,
            ..
        } => super_scale.is_none() && scaled.is_none(),
        Op::SetProjectAi {
            frame_interpolation,
            output_super_scale,
            ..
        } => frame_interpolation.is_none() && output_super_scale.is_none(),
        Op::SetSpeaker { .. }
        | Op::SetPerson { .. }
        | Op::AddSmartBin { .. }
        | Op::RemoveSmartBin { .. }
        | Op::SetSmartBin { .. } => true,
        _ => false,
    }
}

/// Refuse a transaction that names a file of Super Scale (`set_media_ai`'s `scaled`, or the
/// `ai.scaled` of media that `add_media` adds) that is not one that the Super Scale job makes, in
/// the project's `generated/` (video spec §4.2, §7.8): the engine reads such a file in place of
/// its media, and deletes it once another is made, so that a file elsewhere would have it read,
/// and delete, any file. Taking it away is always taken.
///
/// # Errors
/// A file named is not one of `<project>/generated/` named as the job names its files
/// (`-32001`, `out_of_range`, `what: "scaled"`, at the operation's index).
pub(crate) fn check_transaction(engine: &Engine, ops: &[crate::names::Input]) -> Result<(), Fault> {
    check_scaled(ops, Path::new(&engine.project))
}

/// [`check_transaction`] of the project in the folder `project`.
///
/// # Errors
/// As [`check_transaction`].
pub(crate) fn check_scaled(ops: &[crate::names::Input], project: &Path) -> Result<(), Fault> {
    let generated = project.join("generated");
    for (index, input) in ops.iter().enumerate() {
        let Change::Op(op) = &input.change else {
            continue;
        };
        let named = match op {
            Op::SetMediaAi {
                id,
                scaled: Some(Some(scaled)),
                ..
            } => Some((Some(id.as_str()), scaled)),
            Op::AddMedia { media, .. } => media
                .ai
                .scaled
                .as_ref()
                .map(|scaled| (given_id(&media.id), scaled)),
            _ => None,
        };
        let Some((media, scaled)) = named else {
            continue;
        };
        if !scaled_file(&generated, media, Path::new(&scaled.path)) {
            let error = OpError::OutOfRange { what: "scaled" };
            return Err(Fault::refused(&TransactionError::Refused { index, error }));
        }
    }
    Ok(())
}

/// The id that media is added with, where it is given one; none where the engine gives it one
/// (empty, or a name of the transaction, `$name`).
fn given_id(id: &str) -> Option<&str> {
    (!id.is_empty() && !id.starts_with('$')).then_some(id)
}

/// Whether `path` is a file that the Super Scale job made of the media `media` (of any media
/// where none is given), and ends in the name of that file, not in the name of a link to it or
/// in its short name: absolute, a file that lies, its path made canonical (no `..`, link or
/// junction leading out of it), directly in `generated`, the project's `generated/` as the system
/// finds it, and named as the job names its files ([`scaled_name`]).
pub(crate) fn scaled_file(generated: &Path, media: Option<&str>, path: &Path) -> bool {
    if !path.is_absolute() {
        return false;
    }
    let (Ok(file), Ok(folder)) = (path.canonicalize(), generated.canonicalize()) else {
        return false;
    };
    // The path itself ends in that name, not in that of a link to the file or in its short name
    // of Windows: what deletes these files tells by that name whether media names one.
    let says = |name: &str| {
        path.to_str()
            .is_some_and(|path| made::super_scale::called(path, name))
    };
    let named = file
        .file_name()
        .and_then(OsStr::to_str)
        .is_some_and(|name| scaled_name(name, media) && says(name));
    named && file.parent() == Some(folder.as_path()) && file.is_file()
}

/// Whether `name` is the name of a file of Super Scale (video spec §10.4):
/// `<media id>-ss<factor>-<12 hex>.mov`, its factor 2, 3 or 4 and its 12 lowercase hexadecimal
/// digits the first of the digest of its settings; of the media `media` where it is given, else of
/// any id of letters, digits, `-` and `_`.
pub(crate) fn scaled_name(name: &str, media: Option<&str>) -> bool {
    let Some(stem) = name.strip_suffix(".mov") else {
        return false;
    };
    let Some((rest, digest)) = stem.rsplit_once('-') else {
        return false;
    };
    let hex = digest.len() == 12
        && digest
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte));
    let Some(id) = ["-ss2", "-ss3", "-ss4"]
        .iter()
        .find_map(|factor| rest.strip_suffix(factor))
    else {
        return false;
    };
    let of_media = match media {
        Some(media) => id == media,
        None => {
            !id.is_empty()
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        }
    };
    hex && of_media
}

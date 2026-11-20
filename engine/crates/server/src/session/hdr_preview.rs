//! `render.hdr.preview`: what an export of PQ would say of the light of one frame of a timeline
//! and of its HDR Vivid metadata, drawn off screen and measured
//! (`crate::render::hdr::preview`), for the panel that sets `hdr.vivid` of `render.start`.
//! Nothing is written, and nothing of the project changes.

use std::sync::Arc;

use serde_json::value::RawValue;

use super::{Connection, Engine, Reply};
use crate::render::hdr::preview::{preview, Request};
use crate::rpc::{self, Fault};

/// `render.hdr.preview`: see the module's doc and `PROTOCOL.md` (The HDR of an export).
pub(super) async fn hdr_preview(
    engine: &Engine,
    connection: &Connection,
    id: &RawValue,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let request = Request::read(params)?;
    let (project, revision) = {
        let state = engine.state.lock().await;
        (state.history.project().clone(), state.history.revision())
    };
    let probe = Arc::clone(&engine.probe);
    // The frames are drawn and read back off the thread of the connection: a scene is many.
    let result = tokio::task::spawn_blocking(move || preview(&probe, &project, revision, &request))
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))??;
    Ok(match connection.queue(rpc::result_line(id, &result)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

//! `photo.look` (photo spec §15): a part of a photo as it is shown, at its own pixels, as a PNG
//! of 16 bits a channel with the statistics of its channels, for the agent. A stub of W2-01 with
//! the signatures of the spec, which W3-13 writes whole: it refuses as not built yet.

use serde_json::json;
use serde_json::value::RawValue;

use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};

/// Whether `method` is one of this module's: `photo.look`.
pub fn is_method(method: &str) -> bool {
    method == "photo.look"
}

/// `photo.look`: not built yet.
#[allow(
    clippy::unused_async,
    reason = "the signature of the spec, which W3-13 fills"
)]
pub async fn call(
    _engine: &Engine,
    _connection: &mut Connection,
    _kind: Kind,
    _id: &RawValue,
    method: &str,
    _params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    Err(
        Fault::new(rpc::METHOD_NOT_FOUND, format!("{method} is not built yet"))
            .with_data(json!({"reason": "not_yet"}))
            .into(),
    )
}

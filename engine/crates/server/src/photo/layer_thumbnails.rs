//! `photo.layer_thumbnails` (photo spec §18): small pictures of the layers of the current version
//! of a photo and of their masks, for the Layers panel. A stub of W2-01 with the signatures of
//! the spec, which W3-05 writes whole: it refuses as not built yet, and the panel shows the icon
//! of each layer's kind.

use serde_json::json;
use serde_json::value::RawValue;

use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};

/// Whether `method` is one of this module's: `photo.layer_thumbnails`.
pub fn is_method(method: &str) -> bool {
    method == "photo.layer_thumbnails"
}

/// `photo.layer_thumbnails`: not built yet.
#[allow(
    clippy::unused_async,
    reason = "the signature of the spec, which W3-05 fills"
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

//! These requests are also checked against the actual outgoing messages in the
//! desktop tests. Keep private decoders in the modules that own each method.

use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::{metadata, names, Transaction};

const FILE: &str = include_str!("../../../../../desktop/tests/renderer-requests.json");

pub(crate) fn params(method: &str, scenario: Option<&str>) -> Value {
    let samples: Vec<Value> = serde_json::from_str(FILE).unwrap();
    let mut matched = samples
        .into_iter()
        .filter(|sample| sample["method"] == method && sample["scenario"].as_str() == scenario);
    let sample = matched
        .next()
        .unwrap_or_else(|| panic!("missing {method} {scenario:?}"));
    assert!(matched.next().is_none(), "duplicate {method} {scenario:?}");
    sample["params"].clone()
}

/// Check both the current payload and the decoder's refusal of extra fields.
pub(crate) fn read<T: DeserializeOwned>(method: &str) -> T {
    let mut value = params(method, None);
    let decoded =
        serde_json::from_value(value.clone()).unwrap_or_else(|err| panic!("{method}: {err}"));
    value["unexpected_field"] = json!(true);
    assert!(serde_json::from_value::<T>(value).is_err(), "{method}");
    decoded
}

#[test]
fn desktop_requests_use_the_engine_wire_types() {
    // Every (method, scenario) pair is looked up by exactly one decoder below
    // or in the modules owning the private request types. Flag uncovered additions.
    let samples: Vec<Value> = serde_json::from_str(FILE).unwrap();
    assert_eq!(samples.len(), 28, "add a decoder test for each new request");
    let _: crate::analysis::ThumbnailRequest = read("media.thumbnail");
    let _: metadata::Asked = read("media.metadata");
    let raw = RawValue::from_string(params("timeline.thumbnail", None).to_string()).unwrap();
    crate::thumbnail::Request::read(Some(&raw)).unwrap();
    let _: crate::render::Request = read("render.start");
    let _: crate::render::Request = read("render.files");
    let _: crate::photo::export::Request = read("photo.export");
}

#[test]
fn desktop_transactions_decode_every_edit_and_operation() {
    for scenario in [None, Some("speed"), Some("channels")] {
        let given = params("transaction.apply", scenario).to_string();
        let tx: Transaction<'_> = serde_json::from_str(&given).unwrap();
        assert!(!tx.ops.is_empty());
        for op in tx.ops {
            let _: names::Input = serde_json::from_str(op.get()).unwrap();
            let mut typo: Value = serde_json::from_str(op.get()).unwrap();
            typo["unexpected_field"] = json!(true);
            assert!(serde_json::from_value::<names::Input>(typo).is_err());
        }
    }
}

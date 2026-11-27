//! The `analyze` job (spec §11, §13.2): the analysis of the picture of the current version of a
//! photo, cached by the key of its picture unless `force` (which passes the cache over and makes
//! the index of the store give the new one), put into its beauty and reshape layers as the
//! engine's own change (`crate::photo::analysis::outcome`): a `set_layer {content}` of each such
//! layer that changes only its analysis, applied as no step (`JobOutcome::unrecorded`), and only
//! where the version still has that key and those layers are as they were read; a locked layer
//! takes it too (spec §4.2).
//!
//! The engine asks it itself (`crate::photo::analysis::after`) with the `key` it was queued for:
//! one whose photo has a picture of another key by the time it runs does nothing, another having
//! been queued for that key, and so does one whose photo has no layer that needs it any more.
//! The page and the agent ask it with `force` ("Detect faces again"),
//! which puts the new analysis into every beauty and reshape layer of the version. Without
//! `force`, a layer whose analysis is of the version's picture keeps its own.

use columbina_model::Project;
use serde_json::{json, Value};

use super::{JobContext, JobFailure, JobOutcome};
use crate::photo::analysis;

/// What the job is asked: whether to pass the cache over, and, of the engine's own, the key of
/// the picture that it was queued for.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Asked {
    force: bool,
    key: Option<String>,
}

/// The params of the job: `force` (false unless given) and `key` (none unless given).
fn asked(params: &Value) -> Result<Asked, JobFailure> {
    let refused = |what: &str| JobFailure {
        reason: "params",
        message: format!("the job analyze takes {what}"),
        result: None,
    };
    let force = match params.get("force") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(force)) => *force,
        Some(_) => return Err(refused("force as true or false")),
    };
    let key = match params.get("key") {
        None | Some(Value::Null) => None,
        Some(Value::String(key)) => Some(key.clone()),
        Some(_) => return Err(refused("the key of a picture as a string")),
    };
    Ok(Asked { force, key })
}

/// Analyse the picture of the current version of `photo` and put the analysis into its beauty
/// and reshape layers, as the engine's own change: `{analysis, faces, people}` (the hash and the
/// counts).
///
/// # Errors
/// The params are not the job's (`params`), there is no such photo or picture (`missing`), a
/// picture cannot be drawn (`picture`), a model cannot run (`model`, with the result `{model}`),
/// the job is cancelled (`cancelled`), or the analysis cannot be stored (`pixels`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    let asked = asked(params)?;
    let (project, key) = analysis::current(context, photo)?;
    if let Some(queued) = &asked.key {
        // Of the engine's own: none where the picture has another key now (a job was queued for
        // it), or where no layer needs an analysis of it any more.
        if *queued != key || !analysis::needed(&project, photo, &key, &context.parts.pixels) {
            return Ok(nothing(json!({"analysis": null, "faces": 0, "people": 0})));
        }
    }
    let (hash, found) = analysis::analysis_for(context, &project, photo, &key, asked.force)?;
    let result = json!({
        "analysis": hash.0,
        "faces": found.faces.len(),
        "people": found.people.len(),
    });
    // The analysis took long: the layers are read again, so that what was changed of them
    // meanwhile is kept and takes the analysis too; none where the picture changed meanwhile, a
    // job being queued for its key then.
    let (project, now) = analysis::current(context, photo)?;
    if now != key {
        return Ok(nothing(result));
    }
    Ok(analysis::outcome(
        &project,
        photo,
        &key,
        &hash,
        asked.force,
        &context.parts.pixels,
        result,
    ))
}

/// The outcome of a job that changes nothing, telling `result`.
fn nothing(result: Value) -> JobOutcome {
    JobOutcome {
        changes: Vec::new(),
        check: Box::new(|_: &Project| true),
        result,
        unrecorded: true,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::{asked, Asked};

    fn taken(params: &Value) -> Option<Asked> {
        asked(params).ok()
    }

    #[test]
    fn the_job_takes_force_and_the_key_it_was_queued_for_and_refuses_others() {
        let nothing = Asked {
            force: false,
            key: None,
        };
        assert_eq!(taken(&json!({"kind": "analyze"})), Some(nothing));
        assert_eq!(
            taken(&json!({"kind": "analyze", "force": true})),
            Some(Asked {
                force: true,
                key: None
            })
        );
        assert_eq!(
            taken(&json!({"key": "ab", "force": null})),
            Some(Asked {
                force: false,
                key: Some("ab".to_owned())
            })
        );
        assert_eq!(taken(&json!({"force": "yes"})), None);
        assert_eq!(taken(&json!({"key": 3})), None);
    }
}

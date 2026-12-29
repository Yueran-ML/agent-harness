//! The job `blemishes` (photo spec §11, §13.5 item 6): the spots of the faces of the current
//! version of a photo found (`clavilux_retouch::blemish::find`) into its beauty layer, made where
//! it has none, in one step. It analyses the picture first where it is not analysed yet
//! (`crate::photo::analysis::ensure`).
//!
//! The search is the layer's: red spots, the small dark ones too where its blemishes are `red and
//! dark`, moles where it heals moles; a layer whose blemishes are off, and a layer made for the
//! job, look for the red ones. Faces that are off, or narrower than 48 pixels, are not searched.
//! A spot found near one that was taken away by hand (`rejected`), or near one that the layer
//! heals already, is left out, so that a search again brings back nothing that was taken away and
//! heals nothing twice. Where nothing new is found, nothing is changed and no layer is made.
//!
//! Its result is `{spots}`: how many spots it added.

use clavilux_model::beauty::{Beauty, Blemishes, Style};
use clavilux_model::layers::LayerContent;
use serde::Deserialize;
use serde_json::{json, Value};

use super::beauty::{
    beauty_layer, change, failure, find_spots, locked, look_of, merged, snapshot, stopped,
    unchanged, Search,
};
use super::{JobContext, JobFailure, JobOutcome};

/// What the job is asked: nothing but its kind.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The kind of the job, where its fields are given with it.
    #[serde(default, rename = "kind")]
    _kind: Option<String>,
}

/// The spots of the faces of photo `photo` found into its beauty layer.
///
/// # Errors
/// The params are not the job's (`params`); the analysis cannot be made (as `ensure` fails); the
/// job was cancelled (`cancelled`); there is no such photo (`missing`); the beauty layer is
/// locked (`layer_locked`); the composite about a face cannot be drawn (`draw`).
pub fn run(
    context: &mut JobContext<'_>,
    photo: &str,
    params: &Value,
) -> Result<JobOutcome, JobFailure> {
    if !params.is_null() {
        Asked::deserialize(params).map_err(|error| failure("params", error.to_string()))?;
    }
    let (hash, analysis) = crate::photo::analysis::ensure(context, photo)?;
    stopped(context)?;
    let project = snapshot(context);
    let look = look_of(&project, photo)?.clone();
    let found = beauty_layer(&look);
    if found.is_some_and(|(_, layer, _)| !layer.visible) {
        return Err(failure("layer_hidden", "show the beauty layer first"));
    }
    if found.is_some_and(|(_, layer, _)| layer.locked) {
        return Err(locked("beauty"));
    }
    let base = found.map_or_else(made, |(_, _, beauty)| beauty.clone());
    let spots = {
        let search = Search {
            dark: base.blemishes == Blemishes::RedAndDark,
            moles: base.moles,
            faces: &base.faces,
        };
        let until = found.map_or(0, |(at, _, _)| at);
        find_spots(context, &project, photo, &look, &analysis, until, &search)?
    };
    let all = merged(&base.spots, &spots, &base.rejected);
    let added = all.len().saturating_sub(base.spots.len());
    let changes = if added == 0 {
        Vec::new()
    } else {
        let beauty = LayerContent::Beauty(Box::new(Beauty {
            analysis: Some(hash),
            spots: all,
            ..base
        }));
        let layer = found.map(|(_, layer, _)| layer.id.as_str());
        vec![change(photo, layer, "", &beauty, context.name.as_deref())?]
    };
    Ok(JobOutcome {
        changes,
        check: unchanged(photo, look),
        result: json!({ "spots": added }),
        unrecorded: false,
    })
}

/// The beauty layer that the job makes where the version has none: no item but its red
/// blemishes, of no style.
fn made() -> Beauty {
    Beauty {
        style: None,
        strength: 1.0,
        blemishes: Blemishes::Red,
        ..Beauty::styled(Style::Natural, 0.0)
    }
}

#[cfg(test)]
mod tests {
    use clavilux_model::beauty::Spot;

    use super::*;

    fn spot(x: f64, y: f64, radius: f64) -> Spot {
        Spot { x, y, radius }
    }

    #[test]
    fn the_blemish_search_leaves_out_the_spots_near_a_rejected_one() {
        let found = [spot(100.0, 100.0, 4.0), spot(300.0, 200.0, 5.0)];
        let rejected = [spot(101.0, 99.0, 4.0)];
        assert_eq!(
            merged(&[], &found, &rejected),
            vec![spot(300.0, 200.0, 5.0)]
        );
    }

    #[test]
    fn a_spot_healed_already_is_not_found_again() {
        let existing = [spot(100.0, 100.0, 4.0)];
        let found = [spot(102.0, 101.0, 3.0), spot(160.0, 100.0, 3.0)];
        assert_eq!(
            merged(&existing, &found, &[]),
            vec![spot(100.0, 100.0, 4.0), spot(160.0, 100.0, 3.0)]
        );
    }

    #[test]
    fn a_layer_made_for_the_search_is_given_nothing_but_its_red_blemishes() {
        let made = made();
        assert_eq!(made.blemishes, Blemishes::Red);
        assert_eq!(made.style, None);
        for value in [made.smoothing, made.brighten, made.eyes, made.teeth] {
            assert!(value.abs() < 1e-12);
        }
        assert!((made.texture - 1.0).abs() < 1e-12);
        made.check().unwrap();
    }

    #[test]
    fn the_job_takes_its_kind_and_nothing_else() {
        Asked::deserialize(&json!({"kind": "blemishes"})).unwrap();
        Asked::deserialize(&json!({})).unwrap();
        assert!(Asked::deserialize(&json!({"faces": ["f1"]})).is_err());
    }
}

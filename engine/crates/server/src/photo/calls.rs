//! The methods of photos, and what the methods that measure a picture draw of a photo
//! (`PROTOCOL.md`, Photos):
//!
//! - `viewer.photo`: the photo that the timeline monitor shows in place of its timeline, or none,
//!   as it is, uncropped or compared with a look before it ([`super::monitor`],
//!   [`super::compare`]);
//! - `photo.thumbnail`: small pictures of photos as they are graded and framed, for the
//!   filmstrip and the light box of the Photo page ([`thumbnails`]);
//! - `photo.preset_thumbnails`: small pictures of a photo with presets of the Photo page on it,
//!   for the cards of its Presets panel ([`preset_thumbnails`]);
//! - `view.sample` of a photo: the mean of a few pixels about a point of it, in its pixels, drawn
//!   apart at its own size, and at a node of its grade ([`sample`](fn@sample));
//! - `scopes.statistics` of a photo: its figures, drawn apart, at a node of its grade too
//!   ([`statistics`]).

use clavilux_compose::grade::{Look as NodeLook, Show};
use clavilux_compose::sample::{self, Region};
use clavilux_model::grade::Target as GradeTarget;
use clavilux_model::Project;
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::compare::{Compare, Shows};
use super::draw::{photo_of, Output, Request, Showing};
use super::geometry::Area;
use super::Prober;
use crate::probe::{self, NodeAt, Place};
use crate::rpc::{self, Fault};
use crate::scopes::{Scopes, Shown};
use crate::view::Monitor;

/// The most photos that one `photo.thumbnail` draws.
pub const MOST_PHOTOS: usize = 64;

/// The longest side that a photo is drawn at to be measured by `scopes.statistics`.
const MEASURED: u32 = 2048;

/// The params of `viewer.photo`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[allow(
    clippy::option_option,
    reason = "a photo left out, null and named are told apart"
)]
struct AskedPhoto {
    #[serde(default)]
    monitor: Option<Monitor>,
    #[serde(default, deserialize_with = "written")]
    photo: Option<Option<String>>,
    #[serde(default)]
    uncropped: bool,
    #[serde(default)]
    ants: Option<bool>,
    #[serde(default)]
    compare: Option<Compare>,
    #[serde(default)]
    preset: Option<AskedPreset>,
}

/// A preset of the Photo page to try on the photo shown (`viewer.photo`'s `preset`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct AskedPreset {
    preset: String,
    #[serde(default = "full")]
    amount: f64,
}

/// A value that is written, even as `null`, as some: so that one to be cleared is told from a
/// question.
#[allow(
    clippy::option_option,
    reason = "a value left out and null are told apart"
)]
fn written<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(deserializer).map(Some)
}

/// What `viewer.photo` asks: none to say what is shown; a photo to be shown and how, or none.
///
/// # Errors
/// The params are not what it takes (`-32602`); name the source monitor (`reason: monitor`),
/// which shows media; or ask a photo uncropped or compared with none to show (`reason: photo`),
/// or both uncropped and compared (`reason: compare`).
pub fn read_viewer_photo(
    params: Option<&RawValue>,
) -> Result<Option<(Option<String>, Shows)>, Fault> {
    let asked: AskedPhoto = rpc::params(
        "viewer.photo",
        r#"{"photo"?: "p1" | null, "monitor"?: "timeline", "ants"?: false, "uncropped"?: true, "compare"?: {"before": "original" | {"version": 0}, "layout": "split" | "side_by_side"}, "preset"?: {"preset": "builtin:film_warm", "amount"?: 100}}"#,
        params,
    )?;
    if asked.monitor == Some(Monitor::Source) {
        return Err(Fault::params(
            "the source monitor shows media: a photo is shown by the timeline monitor",
        )
        .with_data(json!({"reason": "monitor"})));
    }
    if let Some(preset) = &asked.preset {
        if clavilux_model::photo_preset::check_amount(preset.amount).is_err() {
            return Err(
                Fault::params("an amount is from 0 to 100").with_data(json!({"reason": "amount"}))
            );
        }
    }
    let shows = Shows {
        uncropped: asked.uncropped,
        hide_ants: asked.ants == Some(false),
        compare: asked.compare,
        tried: asked.preset.map(|preset| super::compare::Tried {
            id: preset.preset,
            amount: preset.amount,
            preset: None,
        }),
    };
    let named = matches!(asked.photo, Some(Some(_)));
    if shows != Shows::default() && !named {
        return Err(Fault::params(
            "a photo is shown uncropped, compared or with a preset where one is named to be shown",
        )
        .with_data(json!({"reason": "photo"})));
    }
    let ways = [
        shows.uncropped,
        shows.compare.is_some(),
        shows.tried.is_some(),
    ];
    if ways.iter().filter(|way| **way).count() > 1 {
        return Err(Fault::params(
            "a photo is shown uncropped, to be cropped, compared, or with a preset, one at a time",
        )
        .with_data(json!({"reason": "compare"})));
    }
    Ok(asked.photo.map(|photo| (photo, shows)))
}

/// The params of `photo.thumbnail`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Thumbnails {
    pub photos: Vec<String>,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default = "ninety")]
    pub height: u32,
}

fn ninety() -> u32 {
    90
}

impl Thumbnails {
    /// The params of `photo.thumbnail`.
    ///
    /// # Errors
    /// They are not what it takes (`-32602`): no photo or more than [`MOST_PHOTOS`]
    /// (`photos`), or a width or height that is not from 1 to
    /// [`super::draw::MOST_THUMBNAIL`] (`height`, `width`).
    pub fn read(params: Option<&RawValue>) -> Result<Thumbnails, Fault> {
        let asked: Thumbnails = rpc::params(
            "photo.thumbnail",
            r#"{"photos": ["p1", ...], "height"?: 90, "width"?: 160}"#,
            params,
        )?;
        if asked.photos.is_empty() || asked.photos.len() > MOST_PHOTOS {
            return Err(Fault::params(format!(
                "thumbnails are of 1 to {MOST_PHOTOS} photos, not {}",
                asked.photos.len()
            ))
            .with_data(json!({"reason": "photos"})));
        }
        Self::read_size(asked.width, asked.height)?;
        Ok(asked)
    }

    /// Check the size of a thumbnail: `height`, and `width` where it is given, from 1 to
    /// [`super::draw::MOST_THUMBNAIL`].
    ///
    /// # Errors
    /// One is not (`-32602`, `height` or `width`).
    pub fn read_size(width: Option<u32>, height: u32) -> Result<(), Fault> {
        let most = super::draw::MOST_THUMBNAIL;
        let refused = |reason: &str, message: String| {
            Fault::params(message).with_data(json!({"reason": reason}))
        };
        if !(1..=most).contains(&height) {
            return Err(refused(
                "height",
                format!("a thumbnail is from 1 to {most} pixels high, not {height}"),
            ));
        }
        if width.is_some_and(|width| !(1..=most).contains(&width)) {
            return Err(refused(
                "width",
                format!("a thumbnail is from 1 to {most} pixels wide"),
            ));
        }
        Ok(())
    }
}

/// The thumbnails that `asked` asks for, of `project`: `{"thumbnails": [...]}` in the order
/// asked, each `{"photo", "version", "width", "height", "png"}`, or `{"photo", "error"}` of one
/// that cannot be drawn (`error` as an error of the protocol has it: `code`, `message` and
/// `data`), the others drawn. This blocks.
///
/// # Errors
/// There is no card (`-32004`).
pub fn thumbnails(prober: &Prober, project: &Project, asked: &Thumbnails) -> Value {
    let mut made = Vec::with_capacity(asked.photos.len());
    for photo in &asked.photos {
        let result =
            prober.with(|drawer| drawer.thumbnail(project, photo, asked.width, asked.height));
        made.push(
            result.unwrap_or_else(|fault| json!({"photo": photo, "error": fault_written(&fault)})),
        );
    }
    json!({ "thumbnails": made })
}

/// The params of `photo.preset_thumbnails`.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetThumbnails {
    pub photo: String,
    pub presets: Vec<String>,
    #[serde(default = "full")]
    pub amount: f64,
    #[serde(default)]
    pub width: Option<u32>,
    #[serde(default = "ninety")]
    pub height: u32,
}

fn full() -> f64 {
    clavilux_model::photo_preset::FULL
}

impl PresetThumbnails {
    /// The params of `photo.preset_thumbnails`.
    ///
    /// # Errors
    /// They are not what it takes (`-32602`): no preset or more than [`MOST_PHOTOS`]
    /// (`presets`), an amount that is not from 0 to 100 (`amount`), or a width or height as
    /// `photo.thumbnail` refuses them.
    pub fn read(params: Option<&RawValue>) -> Result<PresetThumbnails, Fault> {
        let asked: PresetThumbnails = rpc::params(
            "photo.preset_thumbnails",
            r#"{"photo": "p1", "presets": ["builtin:film_warm", ...], "amount"?: 100, "height"?: 90, "width"?: 160}"#,
            params,
        )?;
        let refused = |reason: &str, message: String| {
            Fault::params(message).with_data(json!({"reason": reason}))
        };
        if asked.presets.is_empty() || asked.presets.len() > MOST_PHOTOS {
            return Err(refused(
                "presets",
                format!(
                    "thumbnails are of 1 to {MOST_PHOTOS} presets, not {}",
                    asked.presets.len()
                ),
            ));
        }
        if clavilux_model::photo_preset::check_amount(asked.amount).is_err() {
            return Err(refused("amount", "an amount is from 0 to 100".to_owned()));
        }
        // The size is that of `photo.thumbnail`.
        Thumbnails::read_size(asked.width, asked.height)?;
        Ok(asked)
    }
}

/// The grade of the current version of photo `photo` of `project` as it would be with the preset
/// `preset` applied at `amount`, as the edit `apply_photo_preset` makes it (in place of the last
/// preset where that one is as it left it), its nodes of ids that no node of a project has.
///
/// # Errors
/// There is no such photo (`-32602`, `missing`), or it has no current version.
pub fn previewed(
    project: &Project,
    photo: &str,
    preset: &crate::photo_presets::Saved,
    amount: f64,
) -> Result<Project, Fault> {
    let (found, _) = photo_of(project, photo)?;
    let mut tried = project.clone();
    let at = tried
        .photos
        .iter()
        .position(|candidate| candidate.id == found.id)
        .expect("found above");
    let look = tried.photos[at].current_mut().ok_or_else(|| {
        Fault::params(format!("photo {photo} has no current version"))
            .with_data(json!({"reason": "version"}))
    })?;
    // `$` begins no id of a node of a project: these are of the drawing alone.
    let ids: Vec<String> = (1..=preset.look.node_ids().len())
        .map(|k| format!("$preset{k}"))
        .collect();
    let (grade, _) = clavilux_model::photo_preset::applied(
        &look.grade,
        look.preset.as_ref(),
        (&preset.id, &preset.name, &preset.look.with_node_ids(&ids)),
        amount,
        "$photo_tab",
    );
    look.grade = grade;
    look.preset = None;
    Ok(tried)
}

/// The thumbnails of photo `photo` of `project` with each preset of `presets` on it, at
/// `asked.amount` (`photo.preset_thumbnails`): `{"thumbnails": [...]}` in the order asked, each
/// `{"preset", "photo", "version", "width", "height", "png"}` as `photo.thumbnail` draws it, or
/// `{"preset", "error"}` of a preset that is not there. Each is kept once drawn, as the thumbnails
/// of photos are, by what makes its pixels. This blocks.
///
/// # Errors
/// There is no such photo (`-32602`), its picture cannot be read (`-32002`), or there is no card
/// (`-32004`).
pub fn preset_thumbnails(
    prober: &Prober,
    project: &Project,
    asked: &PresetThumbnails,
    presets: &[Result<crate::photo_presets::Saved, Fault>],
) -> Result<Value, Fault> {
    prober.read(project, &asked.photo)?;
    let tried: Vec<Result<Project, Fault>> = presets
        .iter()
        .map(|preset| match preset {
            Ok(preset) => previewed(project, &asked.photo, preset, asked.amount),
            Err(fault) => Err(fault.clone()),
        })
        .collect();
    prober.with(|drawer| {
        let made: Vec<Value> = asked
            .presets
            .iter()
            .zip(&tried)
            .map(|(preset, tried)| {
                let drawn = tried.as_ref().map_err(Clone::clone).and_then(|tried| {
                    drawer.thumbnail(tried, &asked.photo, asked.width, asked.height)
                });
                match drawn {
                    Ok(mut made) => {
                        made["preset"] = json!(preset);
                        made
                    }
                    Err(fault) => json!({"preset": preset, "error": fault_written(&fault)}),
                }
            })
            .collect();
        Ok(json!({ "thumbnails": made }))
    })
}

/// A refusal as an error of the protocol writes it.
fn fault_written(fault: &Fault) -> Value {
    let mut written = json!({"code": fault.code, "message": fault.message});
    if let Some(data) = &fault.data {
        written["data"] = data.clone();
    }
    written
}

/// `project` with the grade of the current version of photo `photo` cut at `node` as `place`
/// says (`crate::probe::cut`): what goes into the node or comes out of it; the key, with the
/// whole grade, shown as Highlight BW shows it.
///
/// # Errors
/// There is no such photo or node, or the grade cut there is not complete (`-32602`).
fn at_node(project: &Project, photo: &str, node: &NodeAt) -> Result<(Project, Showing), Fault> {
    let (found, _) = photo_of(project, photo)?;
    let mut cut = project.clone();
    let index = cut
        .photos
        .iter()
        .position(|candidate| candidate.id == found.id)
        .expect("found above");
    let look = cut.photos[index].current_mut().ok_or_else(|| {
        Fault::params(format!("photo {photo} has no current version"))
            .with_data(json!({"reason": "version"}))
    })?;
    look.effects = None;
    if let Some(grade) = clavilux_model::layers::grade_index(&look.layers) {
        look.layers.truncate(grade + 1);
    }
    look.grade = probe::cut(&look.grade, &node.node, node.place)?;
    let showing = if node.place == Place::Key {
        Showing::Look(NodeLook {
            node: node.node.clone(),
            show: Show::Matte,
        })
    } else {
        Showing::Graded
    };
    Ok((cut, showing))
}

/// The photo that a node of the grade of a photo is of, where it is one; refused where it is the
/// grade of another photo than `photo`, or of an adjustment layer.
///
/// # Errors
/// The node is of the grade of a timeline or a clip, or of another photo (`-32602`, `node`); or
/// of the grade of an adjustment layer of a photo (`-32602`, `layer`).
pub fn node_of_photo(node: Option<&NodeAt>, photo: &str) -> Result<(), Fault> {
    match node.map(|node| &node.grade) {
        None => Ok(()),
        Some(GradeTarget::Photo { photo: of }) if of == photo => Ok(()),
        // What goes into a node of the grade of an adjustment layer is drawn by the stack of the
        // photo's layers, which is not cut at a node as the grade of its version is.
        Some(GradeTarget::Layer { .. }) => Err(Fault::params(
            "a node of a photo's picture is measured in the grade of its version, not of an \
             adjustment layer",
        )
        .with_data(json!({"reason": "layer"}))),
        Some(_) => Err(Fault::params(format!(
            "a node of a photo's picture is of the grade of photo {photo}"
        ))
        .with_data(json!({"reason": "node"}))),
    }
}

/// `view.sample` of photo `photo` of `project`: the mean R'G'B' of the square of `size` pixels
/// about `(x, y)`, in pixels of the photo, drawn apart at its own size as a view shows it; and,
/// with `node`, of what goes into the node of its grade, comes out of it, and its key. This
/// blocks.
///
/// # Errors
/// There is no such photo or node, the point is not on it or the size not odd (`-32602`), its
/// picture cannot be read (`-32002`) or drawn (`-32004`).
pub fn sample(
    prober: &Prober,
    project: &Project,
    photo: &str,
    (x, y, size): (f64, f64, u32),
    node: Option<&NodeAt>,
) -> Result<Value, Fault> {
    node_of_photo(node, photo)?;
    prober.read(project, photo)?;
    prober.with(|drawer| {
        let (width, height) = drawer.output_size(project, photo)?;
        let region = probe::square(x, y, size, width, height)?;
        let area = Area {
            x: region.x,
            y: region.y,
            width: region.width,
            height: region.height,
        };
        let mean = |drawer: &mut super::Drawer,
                    project: &Project,
                    output: Output,
                    showing: Showing|
         -> Result<[f32; 3], Fault> {
            let drawn = drawer.draw(
                project,
                &Request {
                    area: Some(area),
                    output,
                    showing,
                    ..Request::whole(photo, 1.0)
                },
            )?;
            let pixels = sample::read_region(
                &drawn.gpu,
                drawn.target.texture(),
                Region {
                    x: 0,
                    y: 0,
                    width: area.width,
                    height: area.height,
                },
            )
            .map_err(|error| probe::drawing(&error.to_string()))?;
            Ok(sample::mean(&pixels).unwrap_or([0.0; 3]))
        };
        let rgb = mean(&mut *drawer, project, Output::Shown, Showing::Graded)?;
        let mut value = json!({
            "photo": photo,
            "x": x,
            "y": y,
            "size": size,
            "width": width,
            "height": height,
            "region": {"x": region.x, "y": region.y, "width": region.width, "height": region.height},
            "rgb": rgb,
        });
        if let Some(node) = node {
            let mut values = Vec::new();
            for place in [Place::Input, Place::Output, Place::Key] {
                let at = NodeAt {
                    place,
                    ..node.clone()
                };
                let (cut, showing) = at_node(project, photo, &at)?;
                values.push(mean(&mut *drawer, &cut, Output::Graded, showing)?);
            }
            let mut written = node.written();
            written.as_object_mut().map(|object| object.remove("at"));
            written["input"] = json!(values[0]);
            written["output"] = json!(values[1]);
            written["key"] = json!(values[2][0]);
            value["node"] = written;
        }
        Ok(value)
    })
}

/// `scopes.statistics` of photo `photo` of `project`: the figures of the photo drawn apart,
/// whole, its longer side at most 2048 pixels, as a view shows it; or, at `node` of its grade,
/// of what goes into the node or comes out of it, in the space of the grade. This blocks.
///
/// # Errors
/// There is no such photo or node (`-32602`), or its picture cannot be read (`-32002`) or drawn
/// (`-32004`).
pub fn statistics(
    prober: &Prober,
    scopes: &Scopes,
    project: &Project,
    photo: &str,
    bins: u32,
    node: Option<&NodeAt>,
) -> Result<Value, Fault> {
    node_of_photo(node, photo)?;
    prober.read(project, photo)?;
    let (drawn_project, showing, output) = match node {
        Some(node) => {
            let (cut, showing) = at_node(project, photo, node)?;
            (cut, showing, Output::Graded)
        }
        None => (project.clone(), Showing::Graded, Output::Shown),
    };
    let drawn = prober.with(|drawer| {
        let (width, height) = drawer.output_size(&drawn_project, photo)?;
        let long = width.max(height).max(1);
        let scale = (f64::from(MEASURED) / f64::from(long)).min(1.0);
        drawer.draw(
            &drawn_project,
            &Request {
                output,
                showing,
                ..Request::whole(photo, scale)
            },
        )
    })?;
    let shown = Shown::Target {
        gpu: drawn.gpu,
        target: drawn.target,
        frame: 0,
    };
    let mut value = scopes.statistics_by(Monitor::Timeline, &shown, bins, Some(drawn.signal))?;
    if let Some(object) = value.as_object_mut() {
        object.remove("view");
        object.insert("photo".into(), json!(photo));
        if let Some(node) = node {
            object.insert("node".into(), node.written());
        }
    }
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raw(params: &Value) -> Box<RawValue> {
        RawValue::from_string(params.to_string()).unwrap()
    }

    #[test]
    fn viewer_photo_is_asked_with_a_photo_with_none_or_with_nothing() {
        let plain = Shows::default();
        assert_eq!(read_viewer_photo(Some(&raw(&json!({})))).unwrap(), None);
        assert_eq!(
            read_viewer_photo(Some(&raw(&json!({"photo": null})))).unwrap(),
            Some((None, plain.clone()))
        );
        assert_eq!(
            read_viewer_photo(Some(&raw(&json!({"photo": "p1", "monitor": "timeline"})))).unwrap(),
            Some((Some("p1".into()), plain))
        );
        let source = read_viewer_photo(Some(&raw(&json!({"photo": "p1", "monitor": "source"}))))
            .unwrap_err();
        assert_eq!(source.data.unwrap()["reason"], "monitor");
        assert!(read_viewer_photo(Some(&raw(&json!({"photo": 1})))).is_err());
        assert!(read_viewer_photo(Some(&raw(&json!({"clip": "c1"})))).is_err());
    }

    #[test]
    fn viewer_photo_shows_a_photo_uncropped_or_compared_but_not_both() {
        use super::super::compare::{Before, Layout};
        assert_eq!(
            read_viewer_photo(Some(&raw(&json!({"photo": "p1", "uncropped": true})))).unwrap(),
            Some((
                Some("p1".into()),
                Shows {
                    uncropped: true,
                    ..Shows::default()
                }
            ))
        );
        let compared =
            json!({"photo": "p1", "compare": {"before": {"version": 1}, "layout": "side_by_side"}});
        assert_eq!(
            read_viewer_photo(Some(&raw(&compared))).unwrap(),
            Some((
                Some("p1".into()),
                Shows {
                    compare: Some(Compare {
                        before: Before::Version(1),
                        layout: Layout::SideBySide
                    }),
                    ..Shows::default()
                }
            ))
        );
        // As it is, said outright.
        assert_eq!(
            read_viewer_photo(Some(&raw(
                &json!({"photo": "p1", "uncropped": false, "compare": null})
            )))
            .unwrap(),
            Some((Some("p1".into()), Shows::default()))
        );
        for (params, reason) in [
            (json!({"uncropped": true}), "photo"),
            (json!({"photo": null, "uncropped": true}), "photo"),
            (
                json!({"compare": {"before": "original", "layout": "split"}}),
                "photo",
            ),
            (
                json!({"photo": "p1", "uncropped": true, "compare": {"before": "original", "layout": "split"}}),
                "compare",
            ),
            (json!({"preset": {"preset": "builtin:bw_soft"}}), "photo"),
            (
                json!({"photo": "p1", "uncropped": true, "preset": {"preset": "builtin:bw_soft"}}),
                "compare",
            ),
            (
                json!({"photo": "p1", "preset": {"preset": "builtin:bw_soft", "amount": 101}}),
                "amount",
            ),
        ] {
            let refused = read_viewer_photo(Some(&raw(&params))).unwrap_err();
            assert_eq!(refused.code, rpc::INVALID_PARAMS, "{params}");
            assert_eq!(refused.data.unwrap()["reason"], reason, "{params}");
        }
        for params in [
            json!({"photo": "p1", "uncropped": 1}),
            json!({"photo": "p1", "compare": {"before": "first", "layout": "split"}}),
            json!({"photo": "p1", "compare": {"before": "original"}}),
        ] {
            assert!(read_viewer_photo(Some(&raw(&params))).is_err(), "{params}");
        }
    }

    #[test]
    fn viewer_photo_tries_a_preset_on_the_photo_at_an_amount() {
        let asked = read_viewer_photo(Some(&raw(
            &json!({"photo": "p1", "preset": {"preset": "builtin:film_warm", "amount": 40}}),
        )))
        .unwrap()
        .unwrap();
        assert_eq!(asked.0.as_deref(), Some("p1"));
        let tried = asked.1.tried.unwrap();
        assert_eq!(
            (tried.id.as_str(), tried.amount),
            ("builtin:film_warm", 40.0)
        );
        assert!(tried.preset.is_none());
        let full = read_viewer_photo(Some(&raw(
            &json!({"photo": "p1", "preset": {"preset": "pp3"}}),
        )))
        .unwrap()
        .unwrap();
        assert_eq!(full.1.tried.unwrap().amount, 100.0);
        assert!(read_viewer_photo(Some(&raw(
            &json!({"photo": "p1", "preset": {"amount": 40}})
        )))
        .is_err());
    }

    #[test]
    fn preset_thumbnails_are_asked_of_1_to_64_presets_at_an_amount() {
        let asked = PresetThumbnails::read(Some(&raw(
            &json!({"photo": "p1", "presets": ["builtin:film_warm", "pp2"]}),
        )))
        .unwrap();
        assert_eq!((asked.height, asked.width, asked.amount), (90, None, 100.0));
        let reason = |params: Value| {
            PresetThumbnails::read(Some(&raw(&params)))
                .unwrap_err()
                .data
                .unwrap()["reason"]
                .clone()
        };
        assert_eq!(reason(json!({"photo": "p1", "presets": []})), "presets");
        let many: Vec<String> = (0..65).map(|k| format!("pp{k}")).collect();
        assert_eq!(reason(json!({"photo": "p1", "presets": many})), "presets");
        assert_eq!(
            reason(json!({"photo": "p1", "presets": ["pp1"], "amount": -1})),
            "amount"
        );
        assert_eq!(
            reason(json!({"photo": "p1", "presets": ["pp1"], "height": 0})),
            "height"
        );
        assert_eq!(
            reason(json!({"photo": "p1", "presets": ["pp1"], "width": 513})),
            "width"
        );
        assert!(PresetThumbnails::read(Some(&raw(&json!({"presets": ["pp1"]})))).is_err());
    }

    #[test]
    fn a_photo_previewed_with_a_preset_is_as_applying_it_makes_it_and_the_project_is_not_changed() {
        use clavilux_model::photo_preset::builtin;
        let project = super::super::tests::project(
            std::path::Path::new("C:/photos/none.png"),
            (60, 40),
            0,
            false,
        );
        let found = builtin::find("builtin:film_cinema").unwrap();
        let preset = crate::photo_presets::Saved {
            id: found.id(),
            name: found.name.into(),
            look: found.look.clone(),
        };
        let tried = previewed(&project, "p1", &preset, 100.0).unwrap();
        let grade = &tried.photos[0].versions[0].grade;
        assert_eq!(grade.nodes.len(), 2);
        assert!(grade.nodes.iter().all(|node| node.id.starts_with('$')));
        assert!(grade.is_complete());
        assert_eq!(tried.photos[0].versions[0].preset, None);
        // Nothing of the project changes, and at 0 the photo is as it is.
        assert_eq!(
            project.photos[0].versions[0].grade,
            clavilux_model::Grade::default()
        );
        let none = previewed(&project, "p1", &preset, 0.0).unwrap();
        assert_eq!(none, project);
        let missing = previewed(&project, "p9", &preset, 50.0).unwrap_err();
        assert_eq!(missing.data.unwrap()["reason"], "missing");
    }

    #[test]
    fn thumbnails_are_asked_of_1_to_64_photos_at_most_512_pixels_on_a_side() {
        let asked = Thumbnails::read(Some(&raw(&json!({"photos": ["p1", "p2"]})))).unwrap();
        assert_eq!((asked.height, asked.width), (90, None));
        let asked = Thumbnails::read(Some(&raw(
            &json!({"photos": ["p1"], "height": 512, "width": 300}),
        )))
        .unwrap();
        assert_eq!((asked.height, asked.width), (512, Some(300)));
        let reason = |params: Value| {
            Thumbnails::read(Some(&raw(&params)))
                .unwrap_err()
                .data
                .unwrap()["reason"]
                .clone()
        };
        assert_eq!(reason(json!({"photos": []})), "photos");
        assert_eq!(reason(json!({"photos": vec!["p1"; 65]})), "photos");
        assert_eq!(reason(json!({"photos": ["p1"], "height": 0})), "height");
        assert_eq!(reason(json!({"photos": ["p1"], "height": 513})), "height");
        assert_eq!(reason(json!({"photos": ["p1"], "width": 0})), "width");
    }

    #[test]
    fn a_node_of_a_photos_picture_is_of_its_grade() {
        let node = |grade: GradeTarget| NodeAt {
            grade,
            node: "n1".into(),
            place: Place::Output,
            clip: None,
        };
        assert!(node_of_photo(None, "p1").is_ok());
        assert!(
            node_of_photo(Some(&node(GradeTarget::Photo { photo: "p1".into() })), "p1").is_ok()
        );
        for wrong in [
            GradeTarget::Photo { photo: "p2".into() },
            GradeTarget::Timeline {
                timeline: "t1".into(),
            },
        ] {
            let fault = node_of_photo(Some(&node(wrong)), "p1").unwrap_err();
            assert_eq!(fault.data.unwrap()["reason"], "node");
        }
    }

    #[test]
    fn a_node_of_the_grade_of_an_adjustment_layer_is_refused_with_the_reason_layer() {
        let node = NodeAt {
            grade: GradeTarget::Layer {
                photo: "p1".into(),
                layer: "y5".into(),
            },
            node: "n1".into(),
            place: Place::Output,
            clip: None,
        };
        let fault = node_of_photo(Some(&node), "p1").unwrap_err();
        assert_eq!(fault.code, rpc::INVALID_PARAMS);
        assert_eq!(fault.data.unwrap()["reason"], "layer");
    }
}

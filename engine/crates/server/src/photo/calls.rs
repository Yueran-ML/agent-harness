//! The methods of photos, and what the methods that measure a picture draw of a photo
//! (`PROTOCOL.md`, Photos):
//!
//! - `viewer.photo`: the photo that the timeline monitor shows in place of its timeline, or none,
//!   as it is, uncropped or compared with a look before it ([`super::monitor`],
//!   [`super::compare`]);
//! - `photo.thumbnail`: small pictures of photos as they are graded and framed, for the
//!   filmstrip and the light box of the Photo page ([`thumbnails`]);
//! - `view.sample` of a photo: the mean of a few pixels about a point of it, in its pixels, drawn
//!   apart at its own size, and at a node of its grade ([`sample`]);
//! - `scopes.statistics` of a photo: its figures, drawn apart, at a node of its grade too
//!   ([`statistics`]).

use columbina_compose::grade::{Look as NodeLook, Show};
use columbina_compose::sample::{self, Region};
use columbina_model::grade::Target as GradeTarget;
use columbina_model::Project;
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
    compare: Option<Compare>,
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
        r#"{"photo"?: "p1" | null, "monitor"?: "timeline", "uncropped"?: true, "compare"?: {"before": "original" | {"version": 0}, "layout": "split" | "side_by_side"}}"#,
        params,
    )?;
    if asked.monitor == Some(Monitor::Source) {
        return Err(Fault::params(
            "the source monitor shows media: a photo is shown by the timeline monitor",
        )
        .with_data(json!({"reason": "monitor"})));
    }
    let shows = Shows {
        uncropped: asked.uncropped,
        compare: asked.compare,
    };
    let named = matches!(asked.photo, Some(Some(_)));
    if shows != Shows::default() && !named {
        return Err(Fault::params(
            "a photo is shown uncropped or compared where one is named to be shown",
        )
        .with_data(json!({"reason": "photo"})));
    }
    if shows.uncropped && shows.compare.is_some() {
        return Err(Fault::params(
            "a photo is shown uncropped, to be cropped, or compared, not both",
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
        let most = super::draw::MOST_THUMBNAIL;
        let refused = |reason: &str, message: String| {
            Fault::params(message).with_data(json!({"reason": reason}))
        };
        if asked.photos.is_empty() || asked.photos.len() > MOST_PHOTOS {
            return Err(refused(
                "photos",
                format!(
                    "thumbnails are of 1 to {MOST_PHOTOS} photos, not {}",
                    asked.photos.len()
                ),
            ));
        }
        if !(1..=most).contains(&asked.height) {
            return Err(refused(
                "height",
                format!(
                    "a thumbnail is from 1 to {most} pixels high, not {}",
                    asked.height
                ),
            ));
        }
        if asked
            .width
            .is_some_and(|width| !(1..=most).contains(&width))
        {
            return Err(refused(
                "width",
                format!("a thumbnail is from 1 to {most} pixels wide"),
            ));
        }
        Ok(asked)
    }
}

/// The thumbnails that `asked` asks for, of `project`: `{"thumbnails": [...]}` in the order
/// asked, each `{"photo", "version", "width", "height", "png"}`, or `{"photo", "error"}` of one
/// that cannot be drawn (`error` as an error of the protocol has it: `code`, `message` and
/// `data`), the others drawn. This blocks.
///
/// # Errors
/// There is no card (`-32004`).
pub fn thumbnails(prober: &Prober, project: &Project, asked: &Thumbnails) -> Result<Value, Fault> {
    prober.with(|drawer| {
        let made: Vec<Value> = asked
            .photos
            .iter()
            .map(
                |photo| match drawer.thumbnail(project, photo, asked.width, asked.height) {
                    Ok(made) => made,
                    Err(fault) => json!({"photo": photo, "error": fault_written(&fault)}),
                },
            )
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
/// grade of another photo than `photo`.
///
/// # Errors
/// The node is of the grade of a timeline or a clip, or of another photo (`-32602`, `node`).
pub fn node_of_photo(node: Option<&NodeAt>, photo: &str) -> Result<(), Fault> {
    match node.map(|node| &node.grade) {
        None => Ok(()),
        Some(GradeTarget::Photo { photo: of }) if of == photo => Ok(()),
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
            Some((None, plain))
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
                    compare: None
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
                    uncropped: false,
                    compare: Some(Compare {
                        before: Before::Version(1),
                        layout: Layout::SideBySide
                    })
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
}

//! The colour range of `photo.select` (spec §8.3): the key that the qualifier of a corrector makes
//! of the photo shown, as Highlight BW shows it, taken as the mask.
//!
//! The photo is drawn with a grade of its own for the while: one corrector, holding the
//! qualifier, in place of the version's grade, shown as Highlight BW shows that node's key
//! (`Showing::Look` of `Show::Matte`, `Output::Graded`), at the size of the output, in tiles. The
//! key is so of the picture below the grade layer as the grade sees it (the input transform done,
//! the layers below the grade layer put together), as a qualifier of the first node of the
//! version's grade keys it; the layers above the grade layer, which no grade sees, and the
//! effects, whose finish would be laid over the key, are left out of that drawing, and a hidden
//! grade layer is shown for it.

use clavilux_compose::grade::{Look as NodeLook, Show};
use clavilux_model::grade::{Grade, Link, Node, NodeKind, Qualifier, OUTPUT, SOURCE};
use clavilux_model::layers;
use clavilux_model::Project;
use clavilux_pixels::Plane;

use super::wand::{put, to_picture};
use super::{areas, most_texture, no_version, unit_byte, Placement};
use crate::photo::draw::{self, Output, Request, Showing};
use crate::photo::geometry;
use crate::photo::Drawer;
use crate::probe::drawing;
use crate::rpc::Fault;

/// The id of the corrector that holds the qualifier: `$` begins no id of a node of a project,
/// so this is of the drawing alone.
pub(super) const NODE: &str = "$range";

/// The grade that the range is drawn with: one corrector, holding `qualifier`, from the source
/// to the output.
#[must_use]
pub(super) fn grade_of(qualifier: &Qualifier) -> Grade {
    let mut node = Node::corrector(NODE);
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        corrector.qualifier = Some(qualifier.clone());
    }
    let mut grade = Grade {
        nodes: vec![node],
        links: vec![Link::rgb(SOURCE, NODE), Link::rgb(NODE, OUTPUT)],
    };
    grade.sort_links();
    grade
}

/// `project` with the current version of `photo` as the range draws it: graded by
/// [`grade_of`] `qualifier`, with no effects, its layers above the grade layer left out and its
/// grade layer shown. The project itself is not changed.
///
/// # Errors
/// There is no such photo, or it has no current version (`-32602`).
///
/// # Panics
/// Never: the photo is found before it is changed.
pub(super) fn keyed(
    project: &Project,
    photo: &str,
    qualifier: &Qualifier,
) -> Result<Project, Fault> {
    let (found, _) = draw::photo_of(project, photo)?;
    let mut keyed = project.clone();
    let at = keyed
        .photos
        .iter()
        .position(|candidate| candidate.id == found.id)
        .expect("found above");
    let look = keyed.photos[at]
        .current_mut()
        .ok_or_else(|| no_version(found))?;
    look.grade = grade_of(qualifier);
    look.effects = None;
    if let Some(grade) = layers::grade_index(&look.layers) {
        look.layers.truncate(grade + 1);
        look.layers[grade].visible = true;
    }
    Ok(keyed)
}

pub(super) fn preview(
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    qualifier: &Qualifier,
    scale: f64,
) -> Result<Plane<u8>, Fault> {
    let keyed = keyed(project, photo, qualifier)?;
    let drawn = drawer.draw(
        &keyed,
        &Request {
            output: Output::Graded,
            quality: draw::Quality::Draft,
            showing: Showing::Look(NodeLook {
                node: NODE.to_owned(),
                show: Show::Matte,
            }),
            ..Request::whole(photo, scale)
        },
    )?;
    let (width, height) = drawn.target.size();
    let pixels = drawn
        .target
        .read_floats()
        .map_err(|e| drawing(&e.to_string()))?;
    let mut mask = Plane::new(width, height, 0_u8);
    for (value, pixel) in mask.data.iter_mut().zip(pixels.as_chunks::<4>().0) {
        *value = unit_byte(pixel[0]);
    }
    Ok(mask)
}

/// The key of `qualifier` on the current version of `photo`, over its picture (`placement`):
/// drawn at the size of the output, in tiles of [`geometry::TILE`] pixels at most, its key as
/// bytes, then taken back to the picture.
///
/// # Errors
/// There is no such photo (`-32602`), or its picture cannot be read (`-32002`) or drawn
/// (`-32004`).
pub(super) fn key(
    drawer: &mut Drawer,
    project: &Project,
    photo: &str,
    placement: &Placement,
    qualifier: &Qualifier,
) -> Result<Plane<u8>, Fault> {
    let keyed = keyed(project, photo, qualifier)?;
    let output = placement.framing.output;
    let showing = Showing::Look(NodeLook {
        node: NODE.to_owned(),
        show: Show::Matte,
    });
    let mut keys = Plane::new(output.0, output.1, 0_u8);
    for area in areas(output, geometry::TILE.min(most_texture(drawer))) {
        let drawn = drawer.draw(
            &keyed,
            &Request {
                area: Some(area),
                output: Output::Graded,
                showing: showing.clone(),
                ..Request::whole(photo, 1.0)
            },
        )?;
        let floats = drawn
            .target
            .read_floats()
            .map_err(|error| drawing(&error.to_string()))?;
        // Highlight BW writes the key into each of red, green and blue.
        put(&mut keys, area, &floats, |pixel| unit_byte(pixel[0]));
    }
    Ok(to_picture(&keys, placement, 1.0, true))
}

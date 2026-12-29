//! The faces tool of the Photo page (photo spec §7.7, §13.6 item 5): what "show the mesh" of the
//! Beauty tab binds. It changes nothing; it draws, as marks, the face ovals of the analysis of the
//! current version's picture (`crate::photo::analysis::outlines`, the oval of each face's mesh)
//! and the spots that the beauty layer heals, and a click on a face chooses that face (the corners
//! of its rectangle drawn as handles) for the Beauty tab to select it in its list.
//!
//! The analysis is that of the beauty or reshape layer where it is of the picture as it is now
//! (its key), else the one that the pixel store keeps by the picture's key (made by the job
//! `analyze`, or by the engine for another version of the same picture); none where the picture
//! is not analysed. It is looked for again at every pointer event, so that an analysis that the
//! engine puts in while the tool is bound is shown at the next move.
//!
//! The face chosen is kept, and drawn, until another is clicked, a click falls on no face, or the
//! tool is reset or cancelled. Its selection is told in `photo.tool.state.face`, null when
//! cleared, through the same sink as every tool's state.

use std::sync::Arc;

use clavilux_model::layers::{Hash, LayerContent};
use clavilux_model::photo_analysis::{mesh, Analysis, Face};
use clavilux_model::{Look, Project};
use clavilux_pixels::Store;
use clavilux_view::{Button, Cursor, PointerKind};
use serde_json::Value;

use super::{Action, Changed, Tool, ToolContext, ToolEvent, ToolMarks, ToolRefusal, ToolSpec};
use crate::photo::stack::beauty::{analysis_of, contains};

/// The faces tool `spec` asks for, on the photo of `context`.
///
/// # Errors
/// None: it takes no option that could be refused.
#[allow(
    clippy::unnecessary_wraps,
    reason = "every tool is made so (§7.9b); this one takes no option that could be refused"
)]
pub fn make(_spec: &ToolSpec, context: &mut ToolContext<'_>) -> Result<Box<dyn Tool>, ToolRefusal> {
    let mut tool = Faces::default();
    tool.refresh(context);
    tool.warps.refresh(context);
    Ok(Box::new(tool))
}

/// The faces tool, bound.
#[derive(Default)]
struct Faces {
    warps: super::blemish::Warps,
    /// The analysis shown, where the picture is analysed.
    shown: Option<Shown>,
    /// The face chosen last, by its id.
    chosen: Option<String>,
}

/// An analysis shown: its hash, itself, and the outlines of its faces, closed.
struct Shown {
    hash: Hash,
    analysis: Arc<Analysis>,
    outlines: Vec<Vec<[f64; 2]>>,
}

impl Faces {
    /// The analysis of the look of `context` looked for again; whether what is shown changed.
    fn refresh(&mut self, context: &ToolContext<'_>) -> bool {
        let hash = current(context.store, context.project, context.photo, context.look);
        if hash.as_ref() == self.shown.as_ref().map(|shown| &shown.hash) {
            return false;
        }
        self.shown = hash.and_then(|hash| {
            let analysis = analysis_of(context.store, &hash)?;
            let outlines = closed(crate::photo::analysis::outlines(&analysis));
            Some(Shown {
                hash,
                analysis,
                outlines,
            })
        });
        let kept = match (&self.shown, &self.chosen) {
            (Some(shown), Some(face)) => shown.analysis.face(face).is_some(),
            _ => false,
        };
        if !kept {
            self.chosen = None;
        }
        true
    }
}

impl Tool for Faces {
    fn pointer(
        &mut self,
        context: &mut ToolContext<'_>,
        event: &ToolEvent,
    ) -> Result<Changed, ToolRefusal> {
        let refreshed = self.refresh(context);
        self.warps.refresh(context);
        let at = self.warps.beneath(context.store, event.at);
        let clicked = event.kind == PointerKind::Down && event.button == Some(Button::Left);
        if clicked {
            let face = self
                .shown
                .as_ref()
                .and_then(|shown| hit(&shown.analysis, at))
                .map(str::to_owned);
            if face != self.chosen {
                self.chosen = face;
                return Ok(Changed::Face(self.chosen.clone()));
            }
        }
        Ok(if refreshed {
            Changed::Face(self.chosen.clone())
        } else {
            Changed::Nothing
        })
    }

    fn options(
        &mut self,
        context: &mut ToolContext<'_>,
        _options: &Value,
    ) -> Result<Changed, ToolRefusal> {
        self.refresh(context);
        Ok(Changed::Face(self.chosen.clone()))
    }

    fn action(
        &mut self,
        context: &mut ToolContext<'_>,
        action: Action,
    ) -> Result<Changed, ToolRefusal> {
        let refreshed = self.refresh(context);
        let dropped =
            matches!(action, Action::Cancel | Action::Reset) && self.chosen.take().is_some();
        Ok(if refreshed || dropped {
            Changed::Face(self.chosen.clone())
        } else {
            Changed::Nothing
        })
    }

    fn marks(&self, context: &ToolContext<'_>) -> ToolMarks {
        let mut marks = faces_marks(self.shown.as_ref(), self.chosen.as_deref(), context.look);
        for at in marks.lines.iter_mut().flatten().chain(&mut marks.handles) {
            *at = self.warps.above(context.store, *at);
        }
        for (at, _) in &mut marks.rings {
            *at = self.warps.above(context.store, *at);
        }
        marks
    }

    fn cursor(&self) -> Cursor {
        Cursor::Crosshair
    }
}

/// The analysis of the picture of the current version `look` of photo `photo` of `project`: its
/// beauty or reshape layer's where that is of the picture's key now, else the one that `store`
/// keeps by the key; none where there is none.
fn current(store: &Store, project: &Project, photo: &str, look: &Look) -> Option<Hash> {
    let key = crate::photo::store::analysis_key(project, photo)?;
    let named = look.layers.iter().filter_map(|layer| match &layer.content {
        LayerContent::Beauty(beauty) => beauty.analysis.as_ref(),
        LayerContent::Reshape(reshape) => reshape.analysis.as_ref(),
        _ => None,
    });
    for hash in named {
        if analysis_of(store, hash).is_some_and(|analysis| analysis.key == key) {
            return Some(hash.clone());
        }
    }
    store
        .analysis_index()
        .get(&key)
        .map(|digest| Hash(digest.hex()))
}

/// What the tool draws: the outlines of the faces of `shown`, the corners of the rectangle of the
/// face `chosen` as handles, and the spots that the beauty layer of `look` heals, as rings.
fn faces_marks(shown: Option<&Shown>, chosen: Option<&str>, look: &Look) -> ToolMarks {
    let lines = shown.map_or_else(Vec::new, |shown| shown.outlines.clone());
    let handles = shown
        .and_then(|shown| chosen.and_then(|face| shown.analysis.face(face)))
        .map_or_else(Vec::new, |face| {
            let [x, y, width, height] = face.rect;
            vec![
                [x, y],
                [x + width, y],
                [x + width, y + height],
                [x, y + height],
            ]
        });
    let rings = look
        .layers
        .iter()
        .find_map(|layer| {
            if let LayerContent::Beauty(beauty) = &layer.content {
                Some(&beauty.spots)
            } else {
                None
            }
        })
        .map_or_else(Vec::new, |spots| {
            spots
                .iter()
                .map(|spot| ([spot.x, spot.y], spot.radius))
                .collect()
        });
    ToolMarks {
        rings,
        lines,
        dots: Vec::new(),
        handles,
    }
}

/// The face of `analysis` that `at` (picture pixels) lies on: within the oval of its mesh, the
/// narrowest where it lies within several.
fn hit(analysis: &Analysis, at: [f64; 2]) -> Option<&str> {
    analysis
        .faces
        .iter()
        .filter(|face| contains(&oval_of(face), at))
        .min_by(|first, second| first.width.total_cmp(&second.width))
        .map(|face| face.id.as_str())
}

/// The oval of the mesh of `face`, picture pixels.
fn oval_of(face: &Face) -> Vec<[f64; 2]> {
    mesh::OVAL
        .iter()
        .filter_map(|&index| face.landmarks.get(index))
        .map(|point| [point[0], point[1]])
        .collect()
}

/// `outlines`, each closed: its first point again at its end, where it does not end there.
#[allow(
    clippy::float_cmp,
    reason = "an outline that ends where it begins is told to the bit"
)]
fn closed(outlines: Vec<Vec<[f64; 2]>>) -> Vec<Vec<[f64; 2]>> {
    outlines
        .into_iter()
        .map(|mut outline| {
            if let (Some(&first), Some(&last)) = (outline.first(), outline.last()) {
                if first != last {
                    outline.push(first);
                }
            }
            outline
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use clavilux_model::beauty::{Beauty, Blemishes, Spot, Style};
    use clavilux_model::grade::Composite;
    use clavilux_model::layers::Layer;

    use super::*;
    use crate::photo::stack::beauty::samples::{analysis, face, KEY};

    /// The analysis of a picture of 1000 × 600 with a face of width 300 and another of 120.
    fn shown() -> Shown {
        let made = analysis(
            (1000, 600),
            vec![
                face("f1", [300.0, 300.0], 300.0),
                face("f2", [800.0, 300.0], 120.0),
            ],
        );
        let outlines = closed(made.faces.iter().map(oval_of).collect());
        Shown {
            hash: Hash(KEY.into()),
            analysis: Arc::new(made),
            outlines,
        }
    }

    #[test]
    fn a_click_on_a_face_finds_that_face_and_one_beside_them_none() {
        let shown = shown();
        assert_eq!(hit(&shown.analysis, [300.0, 320.0]), Some("f1"));
        assert_eq!(hit(&shown.analysis, [805.0, 300.0]), Some("f2"));
        assert_eq!(hit(&shown.analysis, [560.0, 300.0]), None);
    }

    #[test]
    fn each_outline_is_closed_once() {
        let open = vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0]]];
        assert_eq!(
            closed(open),
            vec![vec![[0.0, 0.0], [4.0, 0.0], [4.0, 3.0], [0.0, 0.0]]]
        );
        let shut = vec![vec![[0.0, 0.0], [4.0, 0.0], [0.0, 0.0]]];
        assert_eq!(closed(shut.clone()), shut);
    }

    #[test]
    fn the_marks_show_the_ovals_the_spots_and_the_face_chosen() {
        let shown = shown();
        let beauty = Beauty {
            style: None,
            blemishes: Blemishes::Off,
            spots: vec![Spot {
                x: 280.0,
                y: 340.0,
                radius: 6.0,
            }],
            ..Beauty::styled(Style::Natural, 0.0)
        };
        let mut look = Look::new("v1");
        look.layers = vec![
            Layer {
                id: "y1".into(),
                name: String::new(),
                content: LayerContent::Beauty(Box::new(beauty)),
                opacity: 1.0,
                blend: Composite::Normal,
                visible: true,
                locked: false,
                mask: None,
            },
            Layer {
                id: "grade".into(),
                name: String::new(),
                content: LayerContent::Grade,
                opacity: 1.0,
                blend: Composite::Normal,
                visible: true,
                locked: false,
                mask: None,
            },
        ];
        let marks = faces_marks(Some(&shown), Some("f2"), &look);
        assert_eq!(marks.lines.len(), 2);
        assert_eq!(marks.lines[0].len(), mesh::OVAL.len() + 1);
        assert_eq!(marks.rings, vec![([280.0, 340.0], 6.0)]);
        let [x, y, width, height] = shown.analysis.faces[1].rect;
        assert_eq!(
            marks.handles,
            vec![
                [x, y],
                [x + width, y],
                [x + width, y + height],
                [x, y + height]
            ]
        );
        let none = faces_marks(None, Some("f2"), &Look::new("v1"));
        assert_eq!(none, ToolMarks::default());
    }
}

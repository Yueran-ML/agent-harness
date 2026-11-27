//! The colour of photos on a card: the project's colour management, with the input transform of
//! photos ([`crate::managed::photo_input`]), and the grades of their versions made ready, as
//! `crate::grading` makes those of a timeline.
//!
//! The colour management of a project is made again only when what it is made of changes (its
//! [`Key`]: the settings, and the input space and LUTs of each media); a grade only when it is
//! another, or the space it is done in is (another luma, S-curve or interpolation of LUTs).
//! Nothing here waits for a thread of its own: a photo drawn just after the colour management of
//! its project changed waits for it to be made.

use std::sync::Arc;

use columbina_compose::grade::{CardLuts, GradeOptions, Prepared};
use columbina_compose::ocio::CardOps;
use columbina_compose::{ColorOp, Gpu};
use columbina_model::color_management::LutInterpolation;
use columbina_model::grade::{Grade, NodeKind};
use columbina_model::Project;

use crate::grading::{LutPlaces, MissingLut};
use crate::managed::{Colour, Key};
use crate::probe::drawing;
use crate::rpc::Fault;

/// How many grades of photos are kept made ready: those of the photos drawn last.
const GRADES_KEPT: usize = 32;

/// How many grades of adjustment layers are kept made ready: those drawn last.
const ADJUSTS_KEPT: usize = 64;

/// The card that the colour is made on, its LUTs and its operations of colour management.
struct Card {
    gpu: Arc<Gpu>,
    luts: CardLuts,
    ops: Arc<CardOps>,
}

/// The colour management of a project, made for photos.
struct Made {
    key: Key,
    colour: Arc<Colour>,
    /// From the space that photos are decoded into to the space of the grades.
    input: Vec<ColorOp>,
    /// From the space of the grades back to the space that photos are decoded into.
    working: Vec<ColorOp>,
}

/// The colour of photos on a card.
pub struct Colouring {
    places: LutPlaces,
    card: Option<Card>,
    made: Option<Made>,
    options: GradeOptions,
    interpolation: LutInterpolation,
    /// The grades made ready, by the photo, the last made last.
    grades: Vec<(String, Arc<Prepared>)>,
    /// The grades of adjustment layers made ready, by the photo and the layer, the last made
    /// last.
    adjusts: Vec<((String, String), Arc<Prepared>)>,
    missing: Vec<MissingLut>,
}

impl Colouring {
    /// The colour of photos whose LUTs are read from `places`, made on a card as it is first
    /// asked for.
    #[must_use]
    pub fn new(places: LutPlaces) -> Colouring {
        Colouring {
            places,
            card: None,
            made: None,
            options: GradeOptions::default(),
            interpolation: LutInterpolation::default(),
            grades: Vec::new(),
            adjusts: Vec::new(),
            missing: Vec::new(),
        }
    }

    /// Make ready the colour management of `project` on `gpu`: nothing where it is of what the
    /// project's is made of and of this card already.
    ///
    /// # Errors
    /// A transform cannot be made (`-32004`, `draw`).
    pub fn update(&mut self, gpu: &Arc<Gpu>, project: &Project) -> Result<(), Fault> {
        let same_card = self
            .card
            .as_ref()
            .is_some_and(|card| Arc::ptr_eq(&card.gpu, gpu));
        if !same_card {
            self.card = Some(Card {
                gpu: Arc::clone(gpu),
                luts: CardLuts::new(
                    Arc::clone(gpu),
                    Arc::clone(&self.places.cache),
                    self.places.roots.clone(),
                ),
                ops: Arc::new(CardOps::new(Arc::clone(gpu))),
            });
            self.made = None;
            self.grades.clear();
            self.adjusts.clear();
        }
        let key = Key::of(project);
        if self.made.as_ref().is_none_or(|made| made.key != key) {
            let card = self.card.as_ref().expect("made above");
            let colour = Colour::make(&card.ops, &self.places, key.clone())
                .map_err(|message| drawing(&message))?;
            let input = crate::managed::photo_input(&card.ops, key.settings())
                .map_err(|message| drawing(&message))?;
            let working = crate::managed::photo_working(&card.ops, key.settings())
                .map_err(|message| drawing(&message))?;
            self.made = Some(Made {
                key,
                colour: Arc::new(colour),
                input,
                working,
            });
        }
        let made = self.made.as_ref().expect("made above");
        let settings = made.key.settings();
        let options = GradeOptions {
            luma: made.colour.luma(),
            s_curve_contrast: settings.s_curve_contrast,
        };
        let interpolation = settings.lut_interpolation;
        if options != self.options || interpolation != self.interpolation {
            self.options = options;
            self.interpolation = interpolation;
            if let Some(card) = &mut self.card {
                card.luts
                    .set_interpolation(crate::managed::interpolation(interpolation));
            }
            self.grades.clear();
            self.adjusts.clear();
        }
        Ok(())
    }

    /// `grade`, of adjustment layer `layer` of photo `photo`, made ready: the one made where it is
    /// the same grade of the same layer; none where it changes nothing, or no card is had yet. The
    /// LUTs that it names and that cannot be read are told with those of the photo's grade
    /// ([`Colouring::missing`]).
    pub fn adjust_grade(
        &mut self,
        photo: &str,
        layer: &str,
        grade: &Grade,
    ) -> Option<Arc<Prepared>> {
        if grade.nodes.is_empty() {
            return None;
        }
        let card = self.card.as_ref()?;
        let kept = self
            .adjusts
            .iter()
            .find(|((of, at), prepared)| of == photo && at == layer && prepared.grade() == grade)
            .map(|(_, prepared)| Arc::clone(prepared));
        let prepared = if let Some(prepared) = kept {
            prepared
        } else {
            card.luts.prepare(grade);
            let prepared = Arc::new(Prepared::new(grade, &self.options, &card.luts));
            self.adjusts
                .retain(|((of, at), _)| !(of == photo && at == layer));
            self.adjusts
                .push(((photo.to_owned(), layer.to_owned()), Arc::clone(&prepared)));
            if self.adjusts.len() > ADJUSTS_KEPT {
                self.adjusts.remove(0);
            }
            prepared
        };
        for name in grade.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Corrector(corrector) => corrector.lut.as_ref(),
            _ => None,
        }) {
            if let Some(message) = card.luts.error(name) {
                self.missing.push(MissingLut {
                    name: name.clone(),
                    message,
                });
            }
        }
        (!prepared.is_identity()).then_some(prepared)
    }

    /// `grade`, of the photo `photo`, made ready: the one made where it is the same grade; none
    /// where it changes nothing, or no card is had yet. The LUTs that it names and that cannot be
    /// read are told ([`Colouring::missing`]).
    pub fn grade(&mut self, photo: &str, grade: &Grade) -> Option<Arc<Prepared>> {
        self.missing.clear();
        if grade.nodes.is_empty() {
            return None;
        }
        let card = self.card.as_ref()?;
        let kept = self
            .grades
            .iter()
            .find(|(id, prepared)| id == photo && prepared.grade() == grade)
            .map(|(_, prepared)| Arc::clone(prepared));
        let prepared = if let Some(prepared) = kept {
            prepared
        } else {
            card.luts.prepare(grade);
            let prepared = Arc::new(Prepared::new(grade, &self.options, &card.luts));
            self.grades.retain(|(id, _)| id != photo);
            self.grades.push((photo.to_owned(), Arc::clone(&prepared)));
            if self.grades.len() > GRADES_KEPT {
                self.grades.remove(0);
            }
            prepared
        };
        for name in grade.nodes.iter().filter_map(|node| match &node.kind {
            NodeKind::Corrector(corrector) => corrector.lut.as_ref(),
            _ => None,
        }) {
            if let Some(message) = card.luts.error(name) {
                self.missing.push(MissingLut {
                    name: name.clone(),
                    message,
                });
            }
        }
        (!prepared.is_identity()).then_some(prepared)
    }

    /// The colour management in force.
    ///
    /// # Panics
    /// None was made yet ([`Colouring::update`]).
    #[must_use]
    pub fn colour(&self) -> &Arc<Colour> {
        &self.made.as_ref().expect("colour made by update").colour
    }

    /// What the colour management in force was made of.
    #[must_use]
    pub fn key(&self) -> Option<&Key> {
        self.made.as_ref().map(|made| &made.key)
    }

    /// The input transform of photos by the colour management in force.
    #[must_use]
    pub fn input(&self) -> &[ColorOp] {
        self.made
            .as_ref()
            .map_or(&[][..], |made| made.input.as_slice())
    }

    /// What takes a photo graded back into the space that photos are decoded into.
    #[must_use]
    pub fn working(&self) -> &[ColorOp] {
        self.made
            .as_ref()
            .map_or(&[][..], |made| made.working.as_slice())
    }

    /// The weights of R, G and B in the luma of the space of the grades.
    #[must_use]
    pub fn luma(&self) -> [f32; 3] {
        self.options.luma
    }

    /// The LUTs that the grade made last names and that cannot be read, with those of the
    /// project's Lookup Tables.
    #[must_use]
    pub fn missing(&self) -> Vec<MissingLut> {
        let mut missing = self.missing.clone();
        if let Some(made) = &self.made {
            missing.extend(made.colour.missing().iter().cloned());
        }
        missing.sort();
        missing.dedup();
        missing
    }
}

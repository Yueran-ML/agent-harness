//! Presets of the Photo page: named looks that one click puts on a photo, as the presets of
//! Lightroom's Develop module put theirs, with an Amount from 0 to 100% that stays to be moved
//! afterwards; and the looks that come with the studio ([`builtin`]).
//!
//! # What a preset sets
//!
//! A preset's look ([`PresetLook`]) is made of two parts, either or both:
//!
//! - **sliders of the Photo tab** (`basic`): any of the thirteen of the node of the Photo tab
//!   ([`crate::grade::basic`]), each at a value of its own. Applied, each is set to it, as
//!   Lightroom sets the settings that a preset holds; the others stay as they are.
//! - **nodes** (`grade`): a grade of correctors and mixers, with no node of the Photo tab, no keys
//!   and no tracked window, complete, which is put after the photo's own nodes as Append Node
//!   Graph puts a grade (p. 3290): curves, the Log wheels of a split tone, the HSL curves of a
//!   film's colours. So a look is built of the studio's own nodes, and no LUT is needed.
//!
//! # The amount
//!
//! A preset is applied at an amount from 0 to 100 (Lightroom's Amount of a preset): 100 is the
//! preset as it is, 0 the photo as it was, and between them the preset weakened, as follows.
//!
//! - A slider that the preset sets goes from what it was ([`AppliedPreset::base`]) to the
//!   preset's value: `(1 − a) · base + a · value`, `a` the amount over 100, within the slider's
//!   bounds; at 0 it is exactly what it was, and at 100 exactly the preset's ([`mix`]).
//! - A corrector of the preset's nodes works at the amount: its Key Output Gain, which is how
//!   strongly a node works (p. 3362), is the preset's times `a`, so that a node of no qualifier and
//!   no window gives the picture that came into it mixed with what it makes of it in the share
//!   `a`. At 100 the gain is the preset's own. A mixer is as it is in the preset; it mixes what
//!   its correctors make. At 0 the preset's nodes are not in the grade at all, so that the grade
//!   is the one that the photo had.
//!
//! The gain is chosen over mixing the parameters of each node towards those that change nothing,
//! as no such mix is there for a LUT, a qualifier or the points of a curve, which a look may have;
//! and over a layer mixer of the whole look over the picture, which would put a node in the grade
//! that the preset does not have, and change the grade of the photo at 100 from the preset's. The
//! gain is a control of `DaVinci Resolve`'s own, which a colourist reads and may set again on the
//! Key palette.
//!
//! # The last preset applied
//!
//! A version of a photo keeps the last preset applied to it ([`AppliedPreset`], the version's
//! `preset`): its id and name, its look as it was put in (its nodes with the ids that they have
//! in the grade), the amount, and the sliders that it sets as they were before. The amount can so
//! be moved again afterwards, as Lightroom's can, and each move is a step of the history, as the
//! version's `preset` is set with the grade. It can be moved while the preset's parts are as the
//! preset left them ([`is_live`]): each slider that it sets at its value for the amount, and each
//! of its nodes in the grade with the settings that it gave it (or, at 0, none of them there).
//! Everything else of the grade may change meanwhile: another slider, a node of the Color page.
//! A manual slider change becomes the base for the next preset. The old nodes are
//! removed if they are unchanged. Manually edited nodes stay in the grade.
//!
//! A preset applied while the last one is so is put in its place: the last one's sliders go back
//! to what they were and its nodes are taken away before the new one is applied, so that trying
//! presets one after another does not pile them up.

use serde::{Deserialize, Serialize};

use crate::grade::basic::SETTINGS;
use crate::grade::{
    check_off_photos, Basic, BasicChange, Grade, Kind, Link, Node, NodeKind, Param, Port, SOURCE,
};
use crate::ops::OpError;
use crate::project::Id;

pub mod builtin;

/// The amount of a preset as it is: all of it.
pub const FULL: f64 = 100.0;

/// The most nodes of the look of a preset.
pub const MOST_NODES: usize = 32;

/// The most characters of the name of a preset.
pub const LONGEST_NAME: usize = 100;

/// The most characters of the id of a preset.
pub const LONGEST_ID: usize = 64;

/// What a preset sets: sliders of the Photo tab, nodes put after a photo's own, or both (see the
/// module).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PresetLook {
    /// The sliders of the Photo tab that it sets, each to its value. Written only where there are
    /// some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub basic: Option<BasicChange>,
    /// The nodes that it puts after a photo's own: a grade from the source to the output. Written
    /// only where there are some.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grade: Option<Grade>,
}

impl PresetLook {
    /// Put the links of its grade in the order of their inputs, as a grade keeps them.
    pub fn sort_links(&mut self) {
        if let Some(grade) = &mut self.grade {
            grade.sort_links();
        }
    }

    /// The ids of its nodes, in their order.
    #[must_use]
    pub fn node_ids(&self) -> Vec<Id> {
        self.grade
            .iter()
            .flat_map(|grade| grade.nodes.iter().map(|node| node.id.clone()))
            .collect()
    }

    /// The look with the nodes of its grade renamed to `ids`, in their order, in its links too.
    /// `ids` has as many ids as it has nodes.
    #[must_use]
    pub fn with_node_ids(&self, ids: &[Id]) -> PresetLook {
        let Some(grade) = &self.grade else {
            return self.clone();
        };
        let name = |id: &str| -> Id {
            grade
                .position(id)
                .and_then(|at| ids.get(at))
                .cloned()
                .unwrap_or_else(|| id.to_owned())
        };
        let mut renamed = Grade {
            nodes: grade
                .nodes
                .iter()
                .map(|node| Node {
                    id: name(&node.id),
                    ..node.clone()
                })
                .collect(),
            links: grade
                .links
                .iter()
                .map(|link| Link {
                    from: name(&link.from),
                    to: name(&link.to),
                    ..link.clone()
                })
                .collect(),
        };
        renamed.sort_links();
        PresetLook {
            basic: self.basic.clone(),
            grade: Some(renamed),
        }
    }

    /// Check it: it sets a slider or has a node; each slider is within its bounds; its grade has
    /// 1 to [`MOST_NODES`] nodes, whose ids, settings and links (in order) are those of a grade,
    /// is complete, and has no node of the Photo tab, no keys and no tracked window.
    ///
    /// # Errors
    /// It sets nothing, sets no slider while it has `basic`, or has a grade of no node, of more
    /// than [`MOST_NODES`] (`look_nodes`) or not complete (`look_incomplete`); a slider is out of its bounds
    /// (`out_of_range`, named as it is written); a node of its grade is not one (as a grade
    /// refuses it), is of the Photo tab (`photo_node`), has keys (`photo_keys`) or a tracked
    /// window (`photo_tracking`).
    pub fn check(&self) -> Result<(), OpError> {
        let wrong = || OpError::OutOfRange { what: "look" };
        if self.basic.is_none() && self.grade.is_none() {
            return Err(wrong());
        }
        if let Some(basic) = &self.basic {
            if basic.is_empty() {
                return Err(wrong());
            }
            basic.applied_to(&Basic::default()).check()?;
        }
        if let Some(grade) = &self.grade {
            if grade.nodes.is_empty() {
                return Err(wrong());
            }
            if grade.nodes.len() > MOST_NODES {
                return Err(OpError::OutOfRange { what: "look_nodes" });
            }
            grade.check()?;
            check_off_photos(grade)?;
            crate::photo::check_grade(grade)?;
            if !grade.is_complete() {
                return Err(OpError::OutOfRange {
                    what: "look_incomplete",
                });
            }
        }
        Ok(())
    }
}

/// A preset as the edit `apply_photo_preset` is given it: its id, its name and its look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preset {
    /// Its id (see [`AppliedPreset::preset`]).
    pub id: String,
    /// Its name (see [`AppliedPreset::name`]); empty where it is left out.
    #[serde(default)]
    pub name: String,
    /// What it sets.
    pub look: PresetLook,
}

impl Preset {
    /// Check it: its id, its name and its look, whose links are put in order first.
    ///
    /// # Errors
    /// One is not as it is to be (`out_of_range`, `preset`, `preset_name`), or its look is not
    /// one ([`PresetLook::check`]).
    pub fn check(&mut self) -> Result<(), OpError> {
        check_id(&self.id)?;
        check_name(&self.name)?;
        self.look.sort_links();
        self.look.check()
    }
}

/// The last preset applied to a version of a photo, kept so that its amount can be moved again
/// (see the module): the version's `preset`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppliedPreset {
    /// The id of the preset: of one that comes with the studio (`builtin:` and its name), or of
    /// one of the user's (`pp` and a number). 1 to [`LONGEST_ID`] characters.
    pub preset: String,
    /// Its name when it was applied, at most [`LONGEST_NAME`] characters: for one that comes
    /// with the studio, its name in English, which a client says in its own language.
    pub name: String,
    /// How much of it is applied, from 0 to [`FULL`].
    pub amount: f64,
    /// Its look as it was put in: its nodes with the ids that they have in the grade.
    pub look: PresetLook,
    /// The sliders that it sets as they were before it was applied (0 where the grade had no
    /// node of the Photo tab): the same sliders as its look's `basic`. Written only where there
    /// are some.
    #[serde(default, skip_serializing_if = "BasicChange::is_empty")]
    pub base: BasicChange,
}

impl AppliedPreset {
    /// Check it: its id, its name and its amount, its look, and its `base` (the sliders of its
    /// look, each within its bounds).
    ///
    /// # Errors
    /// One is not as it is to be (`out_of_range`, `preset`, `preset_name`, `amount`,
    /// `preset_base`), or its look is not one ([`PresetLook::check`]).
    pub fn check(&self) -> Result<(), OpError> {
        check_id(&self.preset)?;
        check_name(&self.name)?;
        check_amount(self.amount)?;
        self.look.check()?;
        let given = |change: &BasicChange| change.given().map(|value| value.is_some());
        let sets = self.look.basic.as_ref().map_or([false; 13], given);
        if given(&self.base) != sets {
            return Err(OpError::OutOfRange {
                what: "preset_base",
            });
        }
        self.base
            .applied_to(&Basic::default())
            .check()
            .map_err(|_| OpError::OutOfRange {
                what: "preset_base",
            })
    }
}

/// Check the id of a preset: 1 to [`LONGEST_ID`] characters, none a control.
///
/// # Errors
/// It is not (`out_of_range`, `preset`).
pub fn check_id(id: &str) -> Result<(), OpError> {
    let count = id.chars().count();
    if count == 0 || count > LONGEST_ID || id.chars().any(char::is_control) {
        Err(OpError::OutOfRange { what: "preset" })
    } else {
        Ok(())
    }
}

/// Check the name of a preset as a version keeps it: at most [`LONGEST_NAME`] characters, none a
/// control.
///
/// # Errors
/// It is not (`out_of_range`, `preset_name`).
pub fn check_name(name: &str) -> Result<(), OpError> {
    if name.chars().count() > LONGEST_NAME || name.chars().any(char::is_control) {
        Err(OpError::OutOfRange {
            what: "preset_name",
        })
    } else {
        Ok(())
    }
}

/// Check an amount: a number from 0 to [`FULL`].
///
/// # Errors
/// It is not (`out_of_range`, `amount`).
pub fn check_amount(amount: f64) -> Result<(), OpError> {
    if amount.is_finite() && (0.0..=FULL).contains(&amount) {
        Ok(())
    } else {
        Err(OpError::OutOfRange { what: "amount" })
    }
}

/// `base` moved `amount` (0 to [`FULL`]) of the way to `value`, within `low` and `high`: `base`
/// itself at 0 and `value` itself at [`FULL`], and `(1 − a) · base + a · value` between them, `a`
/// the amount over [`FULL`].
#[must_use]
pub fn mix(base: f64, value: f64, amount: f64, (low, high): (f64, f64)) -> f64 {
    if amount <= 0.0 {
        base
    } else if amount >= FULL {
        value
    } else {
        let a = amount / FULL;
        ((1.0 - a) * base + a * value).clamp(low, high)
    }
}

/// The node `node` of a preset's look as it is put in at `amount`: a corrector with its Key
/// Output Gain the preset's times the amount over [`FULL`] (the preset's own at [`FULL`]); any
/// other node as it is.
#[must_use]
pub fn at_amount(node: &Node, amount: f64) -> Node {
    let mut node = node.clone();
    if let NodeKind::Corrector(corrector) = &mut node.kind {
        if let Param::Fixed(gain) = corrector.key.output.gain {
            corrector.key.output.gain = Param::Fixed(gain * (amount / FULL));
        }
    }
    node
}

/// The value of the slider `name` of the Photo tab in `grade`: its node of the Photo tab's, or 0
/// where it has none.
#[must_use]
pub fn slider(grade: &Grade, name: &str) -> f64 {
    match grade.photo_node().map(|node| &node.kind) {
        Some(NodeKind::Photo(basic)) => basic.setting(name).unwrap_or(0.0),
        _ => 0.0,
    }
}

/// The sliders of `grade` that `look` sets, as they are there: what the `base` of a preset of
/// that look applied to it is.
#[must_use]
pub fn base_of(grade: &Grade, look: &PresetLook) -> BasicChange {
    let mut base = BasicChange::default();
    if let Some(basic) = &look.basic {
        for (given, (name, _)) in basic.given().iter().zip(SETTINGS) {
            if given.is_some() {
                if let Some(setting) = base.setting_mut(name) {
                    *setting = Some(slider(grade, name));
                }
            }
        }
    }
    base
}

/// The values that the sliders of `basic` are at, at `amount`, from those of `base`: each
/// [`mix`]ed, the others not given.
#[must_use]
pub fn sliders_at(basic: &BasicChange, base: &BasicChange, amount: f64) -> BasicChange {
    let mut out = BasicChange::default();
    for ((value, from), (name, bounds)) in basic.given().iter().zip(base.given()).zip(SETTINGS) {
        if let (Some(value), Some(setting)) = (value, out.setting_mut(name)) {
            *setting = Some(mix(
                from.unwrap_or(bounds.default),
                *value,
                amount,
                (bounds.low, bounds.high),
            ));
        }
    }
    out
}

/// `grade` with the sliders that `values` gives set on its node of the Photo tab. A grade that
/// has none is given one, `id`, first, fed by the source and feeding what the source fed, as the
/// edit `set_photo_basic` gives it; but not where every slider would then be 0, which changes
/// nothing, so that a grade with no such node keeps none where nothing is to be set.
#[must_use]
pub fn with_sliders(grade: &Grade, values: &BasicChange, id: &str) -> Grade {
    let mut grade = grade.clone();
    if let Some(node) = grade
        .nodes
        .first_mut()
        .filter(|node| node.kind.kind() == Kind::Photo)
    {
        if let NodeKind::Photo(basic) = &mut node.kind {
            **basic = values.applied_to(basic);
        }
        return grade;
    }
    let basic = values.applied_to(&Basic::default());
    if basic.is_neutral() {
        return grade;
    }
    for link in &mut grade.links {
        if link.from == SOURCE && link.kind == Port::Rgb {
            id.clone_into(&mut link.from);
        }
    }
    grade.links.push(Link::rgb(SOURCE, id));
    let mut node = Node::new(id, Kind::Photo);
    node.kind = NodeKind::Photo(Box::new(basic));
    grade.nodes.insert(0, node);
    grade.sort_links();
    grade
}

/// `grade` without the nodes `ids` that it has, each taken away as `DaVinci` takes a node away,
/// what came into it linked into what it went into ([`Grade::bridge`]), the last first.
#[must_use]
pub fn without_nodes(grade: &Grade, ids: &[Id]) -> Grade {
    let mut grade = grade.clone();
    for id in ids.iter().rev() {
        let Some(at) = grade.position(id) else {
            continue;
        };
        let bridge = grade.bridge(id);
        grade.nodes.remove(at);
        grade.links.retain(|link| !link.touches(id));
        grade.links.extend(bridge);
        grade.sort_links();
    }
    grade
}

/// `grade` with the nodes of `look` put after its own at `amount` ([`Grade::chained`], each node
/// [`at_amount`]); none at 0.
#[must_use]
pub fn with_nodes(grade: Grade, look: &PresetLook, amount: f64) -> Grade {
    match &look.grade {
        Some(nodes) if amount > 0.0 => {
            let mut weakened = nodes.clone();
            for node in &mut weakened.nodes {
                *node = at_amount(node, amount);
            }
            grade.chained(&weakened)
        }
        _ => grade,
    }
}

/// Whether the parts of the preset `applied` are in `grade` as it left them (see the module):
/// each slider that it sets at its value for its amount (0 where there is no node of the Photo
/// tab), and each of its nodes in the grade with the settings that it gave it, at its amount; or,
/// at an amount of 0, none of its nodes there. What else the grade has, and the labels of its
/// nodes, whether they are enabled or locked and where they lie, do not count.
#[must_use]
pub fn is_live(grade: &Grade, applied: &AppliedPreset) -> bool {
    if let Some(basic) = &applied.look.basic {
        let values = sliders_at(basic, &applied.base, applied.amount);
        for (value, (name, _)) in values.given().iter().zip(SETTINGS) {
            if let Some(value) = value {
                if slider(grade, name).to_bits() != value.to_bits() {
                    return false;
                }
            }
        }
    }
    nodes_live(grade, applied)
}

fn nodes_live(grade: &Grade, applied: &AppliedPreset) -> bool {
    let Some(nodes) = &applied.look.grade else {
        return true;
    };
    if applied.amount <= 0.0
        && nodes
            .nodes
            .iter()
            .all(|node| grade.node(&node.id).is_none())
    {
        return true;
    }
    nodes.nodes.iter().all(|node| {
        grade
            .node(&node.id)
            .is_some_and(|there| there.kind == at_amount(node, applied.amount).kind)
    })
}

/// `grade` without the preset `applied`, which [`is_live`] in it: its sliders back to what they
/// were, and its nodes taken away. A node of the Photo tab that is to be made is `id`.
#[must_use]
pub fn stripped(grade: &Grade, applied: &AppliedPreset, id: &str) -> Grade {
    let grade = match &applied.look.basic {
        Some(_) => with_sliders(grade, &applied.base, id),
        None => grade.clone(),
    };
    without_nodes(&grade, &applied.look.node_ids())
}

/// What a version whose grade is `grade` and whose last preset is `last` becomes as the preset
/// `preset` named `name`, of the look `look` (its nodes of the ids that they are to have), is
/// applied at `amount`: its grade, and the preset as it keeps it. Where `last` [`is_live`], it is
/// taken away first ([`stripped`]). A node of the Photo tab that is to be made is `id`.
#[must_use]
pub fn applied(
    grade: &Grade,
    last: Option<&AppliedPreset>,
    (preset, name, look): (&str, &str, &PresetLook),
    amount: f64,
    id: &str,
) -> (Grade, AppliedPreset) {
    let start = match last {
        Some(last) if is_live(grade, last) => stripped(grade, last, id),
        Some(last) if nodes_live(grade, last) => without_nodes(grade, &last.look.node_ids()),
        _ => grade.clone(),
    };
    let base = base_of(&start, look);
    let mut made = start;
    if let Some(basic) = &look.basic {
        made = with_sliders(&made, &sliders_at(basic, &base, amount), id);
    }
    made = with_nodes(made, look, amount);
    let kept = AppliedPreset {
        preset: preset.to_owned(),
        name: name.to_owned(),
        amount,
        look: look.clone(),
        base,
    };
    (made, kept)
}

/// `grade`, in which the preset `applied` [`is_live`], with the preset at `amount` in place of
/// its own: its sliders at their values for `amount`, and its nodes at `amount`; muted at 0,
/// keeping the existing node order. A node of the Photo tab that is to be made is `id`.
#[must_use]
pub fn retuned(grade: &Grade, applied: &AppliedPreset, amount: f64, id: &str) -> Grade {
    let mut made = match &applied.look.basic {
        Some(basic) => with_sliders(grade, &sliders_at(basic, &applied.base, amount), id),
        None => grade.clone(),
    };
    let Some(nodes) = &applied.look.grade else {
        return made;
    };
    if nodes
        .nodes
        .iter()
        .all(|node| made.position(&node.id).is_none())
    {
        return with_nodes(made, &applied.look, amount);
    }
    for node in &nodes.nodes {
        if let Some(at) = made.position(&node.id) {
            made.nodes[at].kind = at_amount(node, amount).kind;
        }
    }
    made
}

/// The node of `before` whose settings `after` changes while it is locked, where there is one: a
/// locked node's settings are not set (`node_locked`).
#[must_use]
pub fn locked_change(before: &Grade, after: &Grade) -> Option<Id> {
    before
        .nodes
        .iter()
        .filter(|node| node.locked)
        .find(|node| {
            after
                .node(&node.id)
                .is_some_and(|there| there.kind != node.kind)
        })
        .map(|node| node.id.clone())
}

#[cfg(test)]
mod tests;

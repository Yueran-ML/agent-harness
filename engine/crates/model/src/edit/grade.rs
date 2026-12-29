//! The edits of grades: adding nodes as the keys of the Color page add them (Reference Manual
//! 20, p. 3318), taking a node out of its tree, resetting one, copying grades, nodes and single
//! settings from one grade to others (pp. 3285–3297), putting the grades of a clip's group
//! into its own (pp. 3306–3307), setting the sliders of the Photo tab of a photo (or of an
//! adjustment layer of one), applying a preset of the Photo page to photos and moving its amount,
//! and pasting the settings of a photo onto others.

use std::collections::{HashMap, HashSet};

use super::{EditError, Expansion, MOST_PRESERVED_NODES};
use crate::beauty::{Beauty, BeautyCopy, Reshape, ReshapeCopy};
use crate::grade::{
    at_path, patch_at, Basic, BasicChange, Grade, Kind, Link, Node, NodeKind, Port, Target, Window,
    OUTPUT, SOURCE,
};
use crate::keyframes::{aligned, Align, KeyBase};
use crate::layers::{self, Layer, LayerContent};
use crate::lens::Lens;
use crate::ops::{
    apply_done, grade_at, group_of_clip, keeps_node_id, reserve_node_ids, Op, OpError, PhotoChange,
};
use crate::photo::Look;
use crate::photo_effects::Effects;
use crate::photo_preset::{self, AppliedPreset, Preset};
use crate::photo_settings::{self, Settings as PhotoSettings};
use crate::project::{Id, Project};
use crate::raw::CameraRaw;

/// The operations that an edit has been worked out into so far.
#[derive(Default)]
struct Steps {
    done: Vec<Op>,
    inverse: Vec<Op>,
}

impl Steps {
    /// Apply an operation, and give it back as it was done.
    fn apply(&mut self, project: &mut Project, op: Op) -> Result<Op, EditError> {
        let (done, inverse) = apply_done(project, op)?;
        self.done.push(done.clone());
        self.inverse.push(inverse);
        Ok(done)
    }

    fn finish(self) -> Expansion {
        Expansion {
            done: self.done,
            inverse: self.inverse,
            clamped: false,
            created: vec![],
        }
    }
}

/// Where a node is to be added, beside the node that is chosen.
pub(super) enum Beside {
    /// After it (Add Serial, Option-S), with these windows (Option-C, -Q, -G, -B; p. 3187).
    After(Vec<Window>),
    /// Before it (Add Before Current, Shift-S).
    Before,
    /// Beside it, into a parallel mixer (Add Parallel, Option-P).
    Parallel,
    /// Beside it, into a layer mixer, on top (Add Layer, Option-L).
    Layer,
}

/// Keep spatial NR on the first corrector after a change to the source connection.
fn follow_motion(
    steps: &mut Steps,
    project: &mut Project,
    grade: &Target,
    before: &Grade,
) -> Result<(), EditError> {
    let Some(old) = crate::grade::ai::source_node(before) else {
        return Ok(());
    };
    let Some(motion) = old.as_corrector().and_then(|p| p.motion.as_ref()) else {
        return Ok(());
    };
    if motion.spatial.is_none() {
        return Ok(());
    }
    let Some(new) = crate::grade::ai::source_node(grade_at(project, grade)?) else {
        return Ok(());
    };
    if old.id == new.id
        || new
            .as_corrector()
            .is_some_and(|p| p.motion.as_ref().is_some_and(|m| m.spatial.is_some()))
    {
        return Ok(());
    }
    let into = new.id.clone();
    steps.apply(
        project,
        set_params(grade, &old.id, serde_json::json!({"motion":null})),
    )?;
    steps.apply(
        project,
        set_params(grade, &into, serde_json::json!({"motion":motion})),
    )?;
    Ok(())
}

/// Add a corrector beside `node` of `grade`.
pub(super) fn add(
    project: &mut Project,
    grade: &Target,
    node: &str,
    beside: Beside,
) -> Result<Expansion, EditError> {
    let mut steps = Steps::default();
    let g = grade_at(project, grade)?.clone();
    let mut corrector = Node::corrector("");
    match beside {
        Beside::After(windows) => {
            if !g.has_output(node, Port::Rgb).ok_or_else(|| missing(node))? {
                return Err(wrong(&g, node).into());
            }
            let mut links = vec![Link::rgb(node, "")];
            links.extend(g.links_from(node, Port::Rgb).map(|out| Link {
                from: String::new(),
                ..out.clone()
            }));
            if let NodeKind::Corrector(params) = &mut corrector.kind {
                params.windows = windows;
            }
            steps.apply(project, add_node(grade, corrector, links))?;
            follow_motion(&mut steps, project, grade, &g)?;
        }
        Beside::Before => {
            serial_input(&g, node)?;
            let mut links = vec![Link::rgb("", node)];
            if let Some(up) = g.link_into(node, Port::Rgb, 0) {
                links.push(Link::rgb(up.from.clone(), ""));
            }
            steps.apply(project, add_node(grade, corrector, links))?;
        }
        Beside::Parallel | Beside::Layer => {
            let mixer = if matches!(beside, Beside::Parallel) {
                Kind::ParallelMixer
            } else {
                Kind::LayerMixer
            };
            beside_mixer(project, &mut steps, grade, &g, node, mixer)?;
        }
    }
    Ok(steps.finish())
}

/// Add an Outside node after the corrector `node` of `grade` (Add Outside Node, Option-O): "a
/// new node is created immediately after the selected node, with the RGB and key outputs of the
/// first node automatically connected to those of the new node", whose Key Input Invert "is on
/// by default" (pp. 3341–3342). It takes what `node` gave its picture to, as Add Serial does.
pub(super) fn add_outside(
    project: &mut Project,
    grade: &Target,
    node: &str,
) -> Result<Expansion, EditError> {
    let mut steps = Steps::default();
    let g = grade_at(project, grade)?.clone();
    match g.node(node) {
        Some(found) if matches!(found.kind, NodeKind::Corrector(_)) => {}
        None if node != SOURCE && node != OUTPUT => return Err(missing(node).into()),
        _ => return Err(wrong(&g, node).into()),
    }
    let mut outside = Node::corrector("");
    if let NodeKind::Corrector(corrector) = &mut outside.kind {
        corrector.key.input.invert = true;
    }
    let mut links = vec![
        Link::rgb(node, ""),
        Link {
            from: node.into(),
            to: String::new(),
            kind: Port::Key,
            input: 0,
        },
    ];
    links.extend(g.links_from(node, Port::Rgb).map(|out| Link {
        from: String::new(),
        ..out.clone()
    }));
    steps.apply(project, add_node(grade, outside, links))?;
    Ok(steps.finish())
}

/// Add a corrector beside `node` into a mixer of `kind`: into the one that `node` alone goes
/// into, as a new input below its others, or into a new one that takes the place of `node` in
/// what it went into (p. 3334).
fn beside_mixer(
    project: &mut Project,
    steps: &mut Steps,
    grade: &Target,
    g: &Grade,
    node: &str,
    kind: Kind,
) -> Result<(), EditError> {
    serial_input(g, node)?;
    if node == OUTPUT {
        return Err(wrong(g, node).into());
    }
    let up = g.link_into(node, Port::Rgb, 0).map(|l| l.from.clone());
    let outs: Vec<Link> = g.links_from(node, Port::Rgb).cloned().collect();
    let into = |from: Id| up.iter().map(move |up| Link::rgb(up.clone(), from.clone()));
    if let [out] = &outs[..] {
        if g.node(&out.to).is_some_and(|m| m.kind.kind() == kind) {
            let inputs = g.inputs_of(&out.to, Port::Rgb).unwrap_or(0);
            let more = Op::SetNode {
                grade: grade.clone(),
                id: out.to.clone(),
                label: None,
                enabled: None,
                locked: None,
                pos: None,
                params: Some(serde_json::json!({ "inputs": inputs + 1 })),
            };
            steps.apply(project, more)?;
            let mut links: Vec<Link> = into(String::new()).collect();
            links.push(Link {
                from: String::new(),
                to: out.to.clone(),
                kind: Port::Rgb,
                input: inputs,
            });
            steps.apply(project, add_node(grade, Node::corrector(""), links))?;
            return Ok(());
        }
    }
    let added = steps.apply(
        project,
        add_node(grade, Node::corrector(""), into(String::new()).collect()),
    )?;
    let Op::AddNode { node: added, .. } = added else {
        unreachable!("an added node is done as added")
    };
    let mut links = vec![
        Link::rgb(node, ""),
        Link {
            from: added.id,
            to: String::new(),
            kind: Port::Rgb,
            input: 1,
        },
    ];
    links.extend(outs.into_iter().map(|out| Link {
        from: String::new(),
        ..out
    }));
    steps.apply(project, add_node(grade, Node::new("", kind), links))?;
    Ok(())
}

/// Check that a node takes the picture at one input, as a corrector and the output do, so that
/// a node can go before it.
fn serial_input(g: &Grade, node: &str) -> Result<(), EditError> {
    if node == OUTPUT {
        return Ok(());
    }
    match g.node(node) {
        None if node == SOURCE => Err(wrong(g, node).into()),
        None => Err(missing(node).into()),
        Some(n) if matches!(n.kind, NodeKind::Corrector(_)) => Ok(()),
        Some(_) => Err(wrong(g, node).into()),
    }
}

/// Add a corrector at the end of the tree of `grade`: before its output (Append Node,
/// Option-K).
pub(super) fn append_node(project: &mut Project, grade: &Target) -> Result<Expansion, EditError> {
    add(project, grade, OUTPUT, Beside::Before)
}

/// Take `node` out of the tree of `grade` without taking it away, linking what was on either
/// side of it as taking it away does (Extract, p. 3319).
pub(super) fn extract(
    project: &mut Project,
    grade: &Target,
    node: &str,
) -> Result<Expansion, EditError> {
    let g = grade_at(project, grade)?;
    let at = g.position(node).ok_or_else(|| missing(node))?;
    let kept = g.nodes[at].clone();
    let mut steps = Steps::default();
    let remove = Op::RemoveNode {
        grade: grade.clone(),
        id: node.into(),
        links: None,
    };
    steps.apply(project, remove)?;
    let again = Op::AddNode {
        grade: grade.clone(),
        node: kept,
        index: Some(at),
        links: vec![],
    };
    steps.apply(project, again)?;
    Ok(steps.finish())
}

/// Set `node` of `grade` as a new node of its kind is set, keeping its label, whether it is
/// enabled and how many inputs it has.
pub(super) fn reset(
    project: &mut Project,
    grade: &Target,
    node: &str,
) -> Result<Expansion, EditError> {
    let g = grade_at(project, grade)?;
    let n = g.node(node).ok_or_else(|| missing(node))?;
    let params = match &n.kind {
        NodeKind::Corrector(_) => NodeKind::new(Kind::Corrector).params(),
        NodeKind::ParallelMixer(_) => serde_json::json!({}),
        NodeKind::LayerMixer(_) => {
            let default = NodeKind::new(Kind::LayerMixer).params();
            serde_json::json!({ "composite": default["composite"] })
        }
        NodeKind::KeyMixer(mixer) => {
            let default = crate::grade::KeyMixer::default();
            let inputs = vec![default.inputs[0].clone(); mixer.inputs.len()];
            serde_json::json!({ "inputs": inputs, "output": default.output })
        }
        NodeKind::Photo(_) => NodeKind::new(Kind::Photo).params(),
    };
    let clear = matches!(n.kind, NodeKind::Corrector(_));
    let mut steps = Steps::default();
    if clear {
        clear_optional(project, &mut steps, grade, node)?;
    }
    steps.apply(project, set_params(grade, node, params))?;
    Ok(steps.finish())
}

/// Put the grade `from` in place of each grade of `to`, as Copy Grade does (p. 3286), keeping
/// the first `preserve` nodes of each that has as many (Copy Grade: Preserve number of nodes,
/// p. 3285), its keys put on the frames of each as `align` puts them (p. 3287). A grade copied to
/// a grade other than a photo's goes without its node of the Photo tab ([`for_target`]); to a
/// photo that keeps its own (`keep_photo_node`), without it too, after the photo's own.
pub(super) fn copy_grade(
    project: &mut Project,
    from: &Target,
    to: &[Target],
    preserve: u32,
    align: Align,
    keep_photo_node: bool,
) -> Result<Expansion, EditError> {
    let given = Given {
        grade: grade_at(project, from)?.clone(),
        keys: KeyBase::of(project, from),
        align: Some(align),
    };
    copy_given(project, &given, to, preserve, keep_photo_node)
}

/// A grade that is copied or appended whole, given rather than named in the project: a still's
/// of the Gallery (Apply Grade and Append Node Graph of a still, p. 3290).
#[derive(Clone, Debug, PartialEq)]
pub struct Given {
    /// The grade.
    pub grade: Grade,
    /// The frames that its keys count, where they count those of a clip or a timeline (see
    /// [`KeyBase`]).
    pub keys: Option<KeyBase>,
    /// How its keys are put on the frames of each grade that it goes to (Apply Grades Using,
    /// p. 3287), or `None` to put them where they are: No Keyframes, of a grade whose keys are
    /// taken out already (p. 3393).
    pub align: Option<Align>,
}

impl Given {
    /// The grade as it goes to `target`, its keys put on its frames.
    fn to(&self, project: &Project, target: &Target) -> Grade {
        match self.align {
            Some(align) => aligned(&self.grade, self.keys, KeyBase::of(project, target), align),
            None => self.grade.clone(),
        }
    }
}

/// [`copy_grade`] of a grade given whole: what Copy Grade and Apply Grade of a still both are.
/// A node keeps its id, as within a project, where the project can take it; one that the engine
/// could make and has not made yet (of a grade of another project) is given a new id of the
/// engine's, in its order.
pub(super) fn copy_given(
    project: &mut Project,
    given: &Given,
    to: &[Target],
    preserve: u32,
    keep_photo_node: bool,
) -> Result<Expansion, EditError> {
    if to.is_empty() {
        return Err(OpError::OutOfRange { what: "to" }.into());
    }
    if preserve > MOST_PRESERVED_NODES {
        return Err(OpError::OutOfRange {
            what: "preserve_nodes",
        }
        .into());
    }
    let given = Given {
        grade: kept_ids(project, &given.grade)?,
        ..given.clone()
    };
    let mut steps = Steps::default();
    for target in to {
        let had = grade_at(project, target)?.clone();
        let mut copied = for_target(target, given.to(project, target));
        // A photo (or an adjustment layer of one) that keeps its node of the Photo tab: set
        // aside, the copy without its own, and the nodes preserved counted after it; put back
        // first at the end.
        let tab =
            if keep_photo_node && matches!(target, Target::Photo { .. } | Target::Layer { .. }) {
                copied = copied.without_photo_node();
                Some(had.photo_node().cloned())
            } else {
                None
            };
        let had = if tab.is_some() {
            had.without_photo_node()
        } else {
            had
        };
        let kept = preserve as usize;
        let mut value = if kept == 0 || had.nodes.len() < kept {
            copied
        } else {
            let kept = had.nodes[..kept].to_vec();
            preserved(project, &copied, kept)?
        };
        if let Some(Some(node)) = tab {
            if value.nodes.iter().any(|other| other.id == node.id) {
                let fresh = reserve_node_ids(project, &ids_of(&value), 1)?;
                value = renamed(
                    &value,
                    &HashMap::from([(node.id.clone(), fresh[0].clone())]),
                );
            }
            value = value.with_photo_node(node);
        }
        let set = Op::SetGrade {
            grade: target.clone(),
            value,
        };
        steps.apply(project, set)?;
    }
    Ok(steps.finish())
}

/// A grade copied whole to `target`: as it is to a photo or to an adjustment layer of one, whose
/// node of the Photo tab it keeps first; without its node of the Photo tab to any other grade,
/// which has none (only a photo has the Photo tab), what came into that node linked into what it
/// went into.
fn for_target(target: &Target, grade: Grade) -> Grade {
    match target {
        Target::Photo { .. } | Target::Layer { .. } => grade,
        _ => grade.without_photo_node(),
    }
}

/// Set the settings that `change` gives of the node of the Photo tab of photo `photo` (of the
/// grade of its current version), the others kept: a slider of the Photo tab moved, or several
/// at once, as one step (and, in a gesture, a drag of one). A grade that has no such node is
/// given one, as its first node, with those settings and the others at 0: it takes the picture
/// from the source, and gives it to every input that the source fed, in the one `add_node` that
/// adds it. So a photo that nobody adjusted has a grade of no node, and undoing the first move
/// of a slider takes the node away again. With a `layer`, the same is done to the grade of that
/// adjustment layer of the current version ([`Target::Layer`]).
pub(super) fn set_photo_basic(
    project: &mut Project,
    photo: &str,
    layer: Option<&str>,
    change: &BasicChange,
) -> Result<Expansion, EditError> {
    if change.is_empty() {
        return Err(OpError::OutOfRange { what: "settings" }.into());
    }
    let target = match layer {
        Some(layer) => Target::Layer {
            photo: photo.into(),
            layer: layer.into(),
        },
        None => Target::Photo {
            photo: photo.into(),
        },
    };
    let g = grade_at(project, &target)?.clone();
    let mut steps = Steps::default();
    if let Some(node) = g.photo_node() {
        steps.apply(project, set_params(&target, &node.id, change.patch()))?;
    } else {
        let mut node = Node::new("", Kind::Photo);
        node.kind = NodeKind::Photo(Box::new(change.applied_to(&Basic::default())));
        let mut links = vec![Link::rgb(SOURCE, "")];
        links.extend(g.links_from(SOURCE, Port::Rgb).map(|out| Link {
            from: String::new(),
            ..out.clone()
        }));
        steps.apply(
            project,
            Op::AddNode {
                grade: target,
                node,
                index: Some(0),
                links,
            },
        )?;
    }
    Ok(steps.finish())
}

/// The id that a node of the Photo tab that a preset makes has until it is given one of the
/// engine's: a `$` name, which no node of a project has.
const NEW_PHOTO_NODE: &str = "$photo_tab";

/// Check the photos of an edit of presets: one at least, each once.
fn photos_once(photos: &[Id]) -> Result<(), EditError> {
    let mut seen = HashSet::new();
    if photos.is_empty() || !photos.iter().all(|photo| seen.insert(photo.as_str())) {
        return Err(OpError::OutOfRange { what: "photos" }.into());
    }
    Ok(())
}

/// The current version of photo `photo`: its place, its grade and the last preset applied to it.
fn current_version(
    project: &Project,
    photo: &str,
) -> Result<(usize, Grade, Option<AppliedPreset>), EditError> {
    let found = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .ok_or_else(|| OpError::Missing {
            what: "photo",
            id: photo.into(),
        })?;
    let look = found
        .current()
        .ok_or(OpError::OutOfRange { what: "versions" })?;
    Ok((found.version, look.grade.clone(), look.preset.clone()))
}

/// `made` with the node of the Photo tab that a preset made in it, if it made one, given an id
/// of the engine's.
fn photo_node_named(project: &mut Project, made: Grade) -> Result<Grade, EditError> {
    if made.node(NEW_PHOTO_NODE).is_none() {
        return Ok(made);
    }
    let ids = reserve_node_ids(project, &ids_of(&made), 1)?;
    let names = std::iter::once((NEW_PHOTO_NODE.to_owned(), ids[0].clone())).collect();
    Ok(renamed(&made, &names))
}

/// Set the grade of version `index` of photo `photo` from `before` to `made` (where it changes),
/// and its last preset to `preset` (where it changes). A locked node's settings are not set.
fn set_preset_look(
    project: &mut Project,
    steps: &mut Steps,
    (photo, index): (&str, usize),
    (before, made): (&Grade, Grade),
    preset: AppliedPreset,
) -> Result<(), EditError> {
    if let Some(node) = photo_preset::locked_change(before, &made) {
        return Err(OpError::NodeLocked { node }.into());
    }
    if made != *before {
        let set = Op::SetGrade {
            grade: Target::Photo {
                photo: photo.into(),
            },
            value: made,
        };
        steps.apply(project, set)?;
    }
    let had = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .and_then(|found| found.versions.get(index))
        .and_then(|look| look.preset.as_ref());
    if had != Some(&preset) {
        let set = Op::SetVersion {
            photo: photo.into(),
            index,
            name: None,
            media: None,
            live_video: None,
            preset: Some(Some(preset)),
        };
        steps.apply(project, set)?;
    }
    Ok(())
}

/// Apply the preset `preset` at `amount` to the current version of each of `photos` (see
/// [`crate::photo_preset`]): the sliders that it sets moved to its values, its nodes put after
/// the grade's own with new ids of the engine's, in place of the last preset applied where that
/// one's parts are as it left them; and the version keeps it. Each photo is one `set_grade` and
/// one `set_version`.
pub(super) fn apply_photo_preset(
    project: &mut Project,
    photos: &[Id],
    mut preset: Preset,
    amount: f64,
) -> Result<Expansion, EditError> {
    photos_once(photos)?;
    photo_preset::check_amount(amount)?;
    preset.check()?;
    let mut steps = Steps::default();
    for photo in photos {
        let (index, grade, last) = current_version(project, photo)?;
        let mut held = ids_of(&grade);
        if let Some(last) = &last {
            held.extend(last.look.node_ids());
        }
        let ids = reserve_node_ids(project, &held, preset.look.node_ids().len())?;
        let look = preset.look.with_node_ids(&ids);
        let (made, kept) = photo_preset::applied(
            &grade,
            last.as_ref(),
            (&preset.id, &preset.name, &look),
            amount,
            NEW_PHOTO_NODE,
        );
        let made = photo_node_named(project, made)?;
        set_preset_look(project, &mut steps, (photo, index), (&grade, made), kept)?;
    }
    Ok(steps.finish())
}

/// Move the amount of the last preset applied to the current version of each of `photos` to
/// `amount`: its sliders and its nodes set as the preset at that amount sets them, its nodes
/// taken away at 0 and put after the grade's again from 0, and the amount that the version keeps
/// with it. Each photo has a last preset (`missing`, `preset`) whose parts are as it left them
/// (`out_of_range`, `preset_changed`).
pub(super) fn set_photo_preset_amount(
    project: &mut Project,
    photos: &[Id],
    amount: f64,
) -> Result<Expansion, EditError> {
    photos_once(photos)?;
    photo_preset::check_amount(amount)?;
    let mut steps = Steps::default();
    for photo in photos {
        let (index, grade, last) = current_version(project, photo)?;
        let last = last.ok_or_else(|| OpError::Missing {
            what: "preset",
            id: photo.clone(),
        })?;
        if !photo_preset::is_live(&grade, &last) {
            return Err(OpError::OutOfRange {
                what: "preset_changed",
            }
            .into());
        }
        let made = photo_preset::retuned(&grade, &last, amount, NEW_PHOTO_NODE);
        let made = photo_node_named(project, made)?;
        let kept = AppliedPreset { amount, ..last };
        set_preset_look(project, &mut steps, (photo, index), (&grade, made), kept)?;
    }
    Ok(steps.finish())
}

/// Paste `settings` onto the current version of each of `photos` (see
/// [`crate::photo_settings`]): its frame, sliders of the Photo tab, the nodes after the node of the
/// Photo tab, the last preset applied, how its camera raw is developed, its lens corrections, its
/// effects, its beauty and reshape layers, and what is written of it, each part that is given.
/// Each photo is a `set_grade`, a `set_version`, a `set_photo_raw`, a `set_photo_lens`, a
/// `set_photo_effects`, an `add_layer`, `set_layer` or `remove_layer` of each layer and a
/// `set_photo_frame` where they change something, and the rating, flag, label, keywords, title and
/// caption of all of them one `set_photos`, all one step.
pub(super) fn paste_photo_settings(
    project: &mut Project,
    photos: &[Id],
    mut settings: PhotoSettings,
) -> Result<Expansion, EditError> {
    photos_once(photos)?;
    settings.check()?;
    let mut steps = Steps::default();
    let mut written = Vec::new();
    for photo in photos {
        paste_onto(project, &mut steps, photo, &settings)?;
        let change = written_change(project, photo, &settings)?;
        if change != PhotoChange::of(photo.as_str()) {
            written.push(change);
        }
    }
    if !written.is_empty() {
        steps.apply(project, Op::SetPhotos { photos: written })?;
    }
    Ok(steps.finish())
}

/// Paste the frame, the grade and the last preset of `settings` onto the current version of
/// photo `photo`. The last preset is taken away first where it is `null`; the nodes given are put
/// after the node of the Photo tab, each whose id the project cannot take, or the node of the
/// Photo tab holds, given a new one, as the preset given names them; then the sliders are set.
fn paste_onto(
    project: &mut Project,
    steps: &mut Steps,
    photo: &str,
    settings: &PhotoSettings,
) -> Result<(), EditError> {
    let (index, before, last) = current_version(project, photo)?;
    let mut grade = before.clone();
    let mut kept = last.clone();
    if let Some(None) = &settings.preset {
        if let Some(last) = &last {
            if photo_preset::is_live(&grade, last) {
                grade = photo_preset::stripped(&grade, last, NEW_PHOTO_NODE);
            }
        }
        kept = None;
    }
    let mut names = HashMap::new();
    if let Some(given) = &settings.grade {
        let tab = grade.photo_node().map(|node| node.id.clone());
        let renamed_ones: Vec<Id> = given
            .nodes
            .iter()
            .filter(|node| !keeps_node_id(project, &node.id) || tab.as_ref() == Some(&node.id))
            .map(|node| node.id.clone())
            .collect();
        if !renamed_ones.is_empty() {
            let mut held = ids_of(given);
            held.extend(tab);
            let ids = reserve_node_ids(project, &held, renamed_ones.len())?;
            names = renamed_ones.into_iter().zip(ids).collect();
        }
        grade = photo_settings::with_grade(&grade, &renamed(given, &names));
    }
    if let Some(basic) = &settings.basic {
        grade = photo_preset::with_sliders(&grade, basic, NEW_PHOTO_NODE);
    }
    if settings.preset.is_none()
        && settings.grade.is_some()
        && kept
            .as_ref()
            .is_some_and(|preset| !photo_preset::is_live(&grade, preset))
    {
        kept = None;
    }
    if let Some(Some(given)) = &settings.preset {
        let mut given = given.clone();
        if let Some(nodes) = &given.look.grade {
            given.look.grade = Some(renamed(nodes, &names));
        }
        kept = Some(given);
    }
    let grade = photo_node_named(project, grade)?;
    if let Some(node) = photo_preset::locked_change(&before, &grade) {
        return Err(OpError::NodeLocked { node }.into());
    }
    let target = Target::Photo {
        photo: photo.into(),
    };
    if grade != before {
        steps.apply(
            project,
            Op::SetGrade {
                grade: target,
                value: grade,
            },
        )?;
    }
    if kept != last {
        let set = Op::SetVersion {
            photo: photo.into(),
            index,
            name: None,
            media: None,
            live_video: None,
            preset: Some(kept),
        };
        steps.apply(project, set)?;
    }
    if let Some(given) = &settings.raw {
        paste_raw(project, steps, photo, given.as_ref())?;
    }
    paste_parts(project, steps, photo, settings)
}

/// Paste the lens corrections, the effects, the beauty and reshape layers and the frame of
/// `settings` onto the current version of photo `photo`, each where it changes something.
fn paste_parts(
    project: &mut Project,
    steps: &mut Steps,
    photo: &str,
    settings: &PhotoSettings,
) -> Result<(), EditError> {
    if let Some(given) = &settings.lens {
        paste_lens(project, steps, photo, given.as_ref())?;
    }
    if let Some(given) = &settings.effects {
        paste_effects(project, steps, photo, given.as_ref())?;
    }
    if let Some(given) = &settings.beauty {
        if let Some(op) = beauty_paste(project, photo, given.as_ref())? {
            steps.apply(project, op)?;
        }
    }
    // The frame is put on the picture as the legs of the reshape layer pasted grow it; and it is
    // pasted before that layer where the legs grow the picture less than now, so that the crop
    // lies within the picture after each step.
    let now = layers::growth(look_of(project, photo)?);
    let reshape = match &settings.reshape {
        Some(given) => reshape_paste(project, photo, given.as_ref())?,
        None => None,
    };
    let grown = reshape.as_ref().map_or(now, |(_, grown)| *grown);
    let frame = match &settings.frame {
        Some(copied) => frame_paste(project, photo, copied, grown)?,
        None => None,
    };
    let mut tail: Vec<Op> = reshape.map(|(op, _)| op).into_iter().chain(frame).collect();
    if grown < now {
        tail.reverse();
    }
    for op in tail {
        steps.apply(project, op)?;
    }
    Ok(())
}

/// The current version of photo `photo`.
fn look_of<'a>(project: &'a Project, photo: &str) -> Result<&'a Look, EditError> {
    project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .ok_or_else(|| OpError::Missing {
            what: "photo",
            id: photo.into(),
        })?
        .current()
        .ok_or_else(|| OpError::OutOfRange { what: "versions" }.into())
}

/// Set the lens corrections of the current version of photo `photo` to `given`, where that
/// changes them.
fn paste_lens(
    project: &mut Project,
    steps: &mut Steps,
    photo: &str,
    given: Option<&Lens>,
) -> Result<(), EditError> {
    if look_of(project, photo)?.lens.as_ref() != given {
        let set = Op::SetPhotoLens {
            photo: photo.into(),
            lens: given.cloned(),
        };
        steps.apply(project, set)?;
    }
    Ok(())
}

/// Set the effects of the current version of photo `photo` to `given`, where that changes them:
/// effects of no group are none, as the version keeps them.
fn paste_effects(
    project: &mut Project,
    steps: &mut Steps,
    photo: &str,
    given: Option<&Effects>,
) -> Result<(), EditError> {
    let given = given.filter(|effects| !effects.is_empty());
    if look_of(project, photo)?.effects.as_ref() != given {
        let set = Op::SetPhotoEffects {
            photo: photo.into(),
            effects: given.cloned(),
        };
        steps.apply(project, set)?;
    }
    Ok(())
}

/// The `add_layer` of a new layer of `content` of photo `photo`, given an id by the engine and put
/// where a layer of its kind goes.
fn added_layer(photo: &str, content: LayerContent) -> Op {
    Op::AddLayer {
        photo: photo.into(),
        layer: Layer::new("", content),
        index: None,
    }
}

/// The `set_layer` of the content of layer `layer` of photo `photo` alone.
fn layer_content(photo: &str, layer: &str, content: LayerContent) -> Op {
    Op::SetLayer {
        photo: photo.into(),
        layer: layer.into(),
        name: None,
        opacity: None,
        blend: None,
        visible: None,
        locked: None,
        mask: None,
        content: Some(content),
    }
}

/// What pastes `given` as the beauty layer of the current version of photo `photo`, where it
/// changes something: the photo's own beauty layer set to those settings, its analysis and its
/// faces kept and its spots dropped; a new one of them, of no analysis; or, for none, its own taken
/// away.
fn beauty_paste(
    project: &Project,
    photo: &str,
    given: Option<&BeautyCopy>,
) -> Result<Option<Op>, EditError> {
    let own = look_of(project, photo)?
        .layers
        .iter()
        .find_map(|layer| match &layer.content {
            LayerContent::Beauty(beauty) => Some((layer.id.as_str(), beauty)),
            _ => None,
        });
    Ok(match (given, own) {
        (None, None) => None,
        (None, Some((id, _))) => Some(Op::RemoveLayer {
            photo: photo.into(),
            layer: id.into(),
        }),
        (Some(copy), None) => Some(added_layer(
            photo,
            LayerContent::Beauty(Box::new(Beauty::from_copy(copy))),
        )),
        (Some(copy), Some((id, beauty))) => {
            let made = Beauty {
                analysis: beauty.analysis.clone(),
                faces: beauty.faces.clone(),
                ..Beauty::from_copy(copy)
            };
            (made != **beauty)
                .then(|| layer_content(photo, id, LayerContent::Beauty(Box::new(made))))
        }
    })
}

/// What pastes `given` as the reshape layer of the current version of photo `photo`, where it
/// changes something, with the rows that the legs grow its picture by after it: the photo's own
/// reshape layer set to those settings, its analysis, faces, band and person kept; a new one of
/// them, of no analysis, band or person; or, for none, its own taken away.
fn reshape_paste(
    project: &Project,
    photo: &str,
    given: Option<&ReshapeCopy>,
) -> Result<Option<(Op, u32)>, EditError> {
    let own = look_of(project, photo)?
        .layers
        .iter()
        .find_map(|layer| match &layer.content {
            LayerContent::Reshape(reshape) => Some((layer.id.as_str(), reshape)),
            _ => None,
        });
    Ok(match (given, own) {
        (None, None) => None,
        (None, Some((id, _))) => Some((
            Op::RemoveLayer {
                photo: photo.into(),
                layer: id.into(),
            },
            0,
        )),
        (Some(copy), None) => {
            let made = Reshape::from_copy(copy);
            let grown = made.grow();
            Some((
                added_layer(photo, LayerContent::Reshape(Box::new(made))),
                grown,
            ))
        }
        (Some(copy), Some((id, reshape))) => {
            let made = Reshape {
                analysis: reshape.analysis.clone(),
                person: reshape.person.clone(),
                band: reshape.band,
                faces: reshape.faces.clone(),
                ..Reshape::from_copy(copy)
            };
            if made == **reshape {
                None
            } else {
                let grown = made.grow();
                Some((
                    layer_content(photo, id, LayerContent::Reshape(Box::new(made))),
                    grown,
                ))
            }
        }
    })
}

/// The `set_photo_frame` that pastes the frame `copied` onto the current version of photo `photo`,
/// where it changes it: on its picture grown by `grown` rows at the bottom.
fn frame_paste(
    project: &Project,
    photo: &str,
    copied: &photo_settings::CopiedFrame,
    grown: u32,
) -> Result<Option<Op>, EditError> {
    let (width, height) = picture_of_photo(project, photo)?;
    let frame = copied.on(width, height.saturating_add(grown));
    let had = &look_of(project, photo)?.frame;
    Ok((*had != frame).then(|| Op::SetPhotoFrame {
        photo: photo.into(),
        frame,
    }))
}

/// Set how the current version of photo `photo` develops its camera raw to `given`, where that
/// changes it: settings of nothing are none, as the version keeps them.
fn paste_raw(
    project: &mut Project,
    steps: &mut Steps,
    photo: &str,
    given: Option<&CameraRaw>,
) -> Result<(), EditError> {
    let given = given.filter(|raw| !raw.is_empty()).cloned();
    let had = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .and_then(|found| found.current())
        .and_then(|look| look.raw.as_ref());
    if had != given.as_ref() {
        let set = Op::SetPhotoRaw {
            photo: photo.into(),
            raw: given,
        };
        steps.apply(project, set)?;
    }
    Ok(())
}

/// The size of the upright picture that the current version of photo `photo` starts from.
fn picture_of_photo(project: &Project, photo: &str) -> Result<(u32, u32), EditError> {
    let found = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .ok_or_else(|| OpError::Missing {
            what: "photo",
            id: photo.into(),
        })?;
    let look = found
        .current()
        .ok_or(OpError::OutOfRange { what: "versions" })?;
    let media = look.media.as_deref().unwrap_or(&found.media);
    project
        .media
        .iter()
        .find(|each| each.id == media)
        .and_then(|media| crate::photo::upright_still(media))
        .ok_or_else(|| {
            OpError::OutOfRange {
                what: "photo_media",
            }
            .into()
        })
}

/// What `settings` writes of photo `photo` that it does not have already: its rating, flag,
/// label, keywords, title and caption, each where it is given and is other than the photo's.
fn written_change(
    project: &Project,
    photo: &str,
    settings: &PhotoSettings,
) -> Result<PhotoChange, EditError> {
    let found = project
        .photos
        .iter()
        .find(|each| each.id == photo)
        .ok_or_else(|| OpError::Missing {
            what: "photo",
            id: photo.into(),
        })?;
    let mut change = PhotoChange::of(photo);
    change.rating = settings.rating.filter(|rating| *rating != found.rating);
    change.flag = settings.flag.filter(|flag| *flag != found.flag);
    change.label = settings.label.filter(|label| *label != found.label);
    change.keywords = settings
        .keywords
        .clone()
        .filter(|keywords| *keywords != found.keywords);
    change.title = settings.title.clone().filter(|title| *title != found.title);
    change.caption = settings
        .caption
        .clone()
        .filter(|caption| *caption != found.caption);
    Ok(change)
}

/// `grade` with each node whose id the project cannot take given a new one of the engine's.
fn kept_ids(project: &mut Project, grade: &Grade) -> Result<Grade, EditError> {
    let renamed_ones: Vec<Id> = grade
        .nodes
        .iter()
        .filter(|node| !keeps_node_id(project, &node.id))
        .map(|node| node.id.clone())
        .collect();
    if renamed_ones.is_empty() {
        return Ok(grade.clone());
    }
    let ids = reserve_node_ids(project, &ids_of(grade), renamed_ones.len())?;
    Ok(renamed(grade, &renamed_ones.into_iter().zip(ids).collect()))
}

/// The grade `copied` with `kept`, the first nodes of the grade it is put in place of, in the
/// places of its first nodes: each of them of the kind of the node it takes the place of, with
/// as many inputs, so that the links of `copied` fit it. A node of `copied` after them whose id
/// one of `kept` holds is given a new one.
fn preserved(project: &mut Project, copied: &Grade, kept: Vec<Node>) -> Result<Grade, EditError> {
    if copied.nodes.len() < kept.len() {
        return Err(OpError::OutOfRange {
            what: "preserve_nodes",
        }
        .into());
    }
    let mut names: HashMap<Id, Id> = HashMap::new();
    for (node, place) in kept.iter().zip(&copied.nodes) {
        let fits = node.kind.kind() == place.kind.kind()
            && [Port::Rgb, Port::Key]
                .iter()
                .all(|port| node.kind.inputs(*port) == place.kind.inputs(*port));
        if !fits {
            return Err(OpError::WrongNode {
                node: node.id.clone(),
                kind: node.kind.kind().name(),
            }
            .into());
        }
        names.insert(place.id.clone(), node.id.clone());
    }
    let rest = &copied.nodes[kept.len()..];
    let held: HashSet<Id> = kept
        .iter()
        .chain(rest)
        .map(|node| node.id.clone())
        .collect();
    let taken: Vec<Id> = rest
        .iter()
        .filter(|node| kept.iter().any(|k| k.id == node.id))
        .map(|node| node.id.clone())
        .collect();
    let ids = reserve_node_ids(project, &held, taken.len())?;
    names.extend(taken.into_iter().zip(ids));
    let mut value = renamed(copied, &names);
    // A node kept lies where the node it takes the place of lies, so that the layout of the
    // copied grade, whose structure it is, holds.
    let count = kept.len();
    let kept: Vec<Node> = kept
        .into_iter()
        .zip(&copied.nodes)
        .map(|(node, place)| Node {
            pos: place.pos,
            ..node
        })
        .collect();
    value.nodes.splice(..count, kept);
    Ok(value)
}

/// `grade` with the nodes that `names` names given the names it gives them, in its links too.
fn renamed(grade: &Grade, names: &HashMap<Id, Id>) -> Grade {
    let name = |id: &Id| names.get(id).unwrap_or(id).clone();
    let mut value = Grade {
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
    value.sort_links();
    value
}

/// `grade` with new ids for its nodes, of the shape of those the engine makes, in their order,
/// for a grade whose nodes hold `held`.
fn anew(project: &mut Project, grade: &Grade, held: &HashSet<Id>) -> Result<Grade, EditError> {
    let ids = reserve_node_ids(project, held, grade.nodes.len())?;
    let names = grade.nodes.iter().map(|n| n.id.clone()).zip(ids).collect();
    Ok(renamed(grade, &names))
}

/// The ids of the nodes of `grade`.
fn ids_of(grade: &Grade) -> HashSet<Id> {
    grade.nodes.iter().map(|n| n.id.clone()).collect()
}

/// Add the nodes of the grade `from` to the end of each grade of `to`, as Append Node Graph
/// does (p. 3290): what went into the output of the grade goes into what the source went into
/// in `from`, and what went into the output of `from` goes into the output. The nodes added are
/// given new ids, in their order, and their keys are put on the frames of each as `align` puts
/// them (p. 3287). The node of the Photo tab of `from` is not added: a grade has one at most, as
/// its first node, and only a photo's has one ([`Grade::without_photo_node`]).
pub(super) fn append_node_graph(
    project: &mut Project,
    from: &Target,
    to: &[Target],
    align: Align,
) -> Result<Expansion, EditError> {
    let given = Given {
        grade: grade_at(project, from)?.clone(),
        keys: KeyBase::of(project, from),
        align: Some(align),
    };
    append_given(project, &given, to)
}

/// [`append_node_graph`] of a grade given whole: what Append Node Graph of a grade, of a still
/// and of one node (Append Node to Selected Clips, p. 3297) all are. The nodes added lie right of
/// those of each grade (see [`Grade::chained`]).
pub(super) fn append_given(
    project: &mut Project,
    given: &Given,
    to: &[Target],
) -> Result<Expansion, EditError> {
    if to.is_empty() {
        return Err(OpError::OutOfRange { what: "to" }.into());
    }
    let mut steps = Steps::default();
    for target in to {
        let had = grade_at(project, target)?.clone();
        // The grade appended to keeps its own node of the Photo tab, first, or has none.
        let added = given.to(project, target).without_photo_node();
        let added = anew(project, &added, &ids_of(&had))?;
        let set = Op::SetGrade {
            grade: target.clone(),
            value: had.chained(&added),
        };
        steps.apply(project, set)?;
    }
    Ok(steps.finish())
}

/// Put the nodes of the pre-clip grade of the group of each of `clips` before the nodes of its
/// grade, and those of the post-clip grade after them, and take it out of the group, as
/// Collapse Group Grades does (pp. 3306–3307). The group keeps its grades, and its other clips.
///
/// The picture goes through the nodes in the order that it went through the three grades
/// (p. 3330), and their keyframes are at the frames they were at, as the three count the frames
/// of the clip's source alike (see [`crate::keyframes`]). The nodes put in are given new ids, those of the pre-clip grade first;
/// the clip's own keep theirs. A grade of the group without nodes puts none in; one that is not
/// complete is put in as it is, which leaves the clip's grade not complete, as `DaVinci` copies
/// "all nodes".
pub(super) fn collapse_group_grades(
    project: &mut Project,
    timeline: &str,
    clips: &[Id],
) -> Result<Expansion, EditError> {
    if clips.is_empty() {
        return Err(OpError::OutOfRange { what: "clips" }.into());
    }
    let mut steps = Steps::default();
    for clip in clips {
        let group = group_of_clip(project, timeline, clip)?
            .ok_or_else(|| OpError::Ungrouped { clip: clip.clone() })?;
        let target = Target::Clip {
            timeline: timeline.into(),
            clip: clip.clone(),
        };
        let own = grade_at(project, &target)?.clone();
        let pre_clip = Target::PreClip {
            group: group.clone(),
        };
        let pre = grade_at(project, &pre_clip)?.clone();
        let post = grade_at(project, &Target::PostClip { group })?.clone();
        if !pre.nodes.is_empty() || !post.nodes.is_empty() {
            let mut held = ids_of(&own);
            let mut value = own.clone();
            if !pre.nodes.is_empty() {
                let pre = anew(project, &pre, &held)?;
                held.extend(ids_of(&pre));
                value = pre.chained(&value);
            }
            if !post.nodes.is_empty() {
                let post = anew(project, &post, &held)?;
                value = value.chained(&post);
            }
            let set = Op::SetGrade {
                grade: target.clone(),
                value,
            };
            steps.apply(project, set)?;
            follow_motion(&mut steps, project, &target, &own)?;
        }
        let leave = Op::SetClipGroup {
            timeline: timeline.into(),
            clip: clip.clone(),
            group: None,
        };
        steps.apply(project, leave)?;
    }
    Ok(steps.finish())
}

/// Set the setting at `param`, a path of fields written with dots, of `to_node` of the grade
/// `to` to what it is in `from_node` of the grade `from`, as Paste Value does (p. 3286).
pub(super) fn paste_value(
    project: &mut Project,
    (from, from_node): (&Target, &str),
    (to, to_node): (&Target, &str),
    param: &str,
) -> Result<Expansion, EditError> {
    let source = grade_at(project, from)?
        .node(from_node)
        .ok_or_else(|| missing(from_node))?;
    let target = grade_at(project, to)?
        .node(to_node)
        .ok_or_else(|| missing(to_node))?;
    let value = at_path(&source.kind.params(), param)
        .filter(|_| at_path(&target.kind.params(), param).is_some())
        .cloned()
        .ok_or(OpError::OutOfRange { what: "param" })?;
    let mut steps = Steps::default();
    steps.apply(project, set_params(to, to_node, patch_at(param, value)))?;
    Ok(steps.finish())
}

/// Set `to_node` of the grade `to` as `from_node` of the grade `from` is set, as pasting a node
/// does (p. 3320). The nodes are of one kind.
pub(super) fn paste_node(
    project: &mut Project,
    (from, from_node): (&Target, &str),
    (to, to_node): (&Target, &str),
) -> Result<Expansion, EditError> {
    let source = grade_at(project, from)?
        .node(from_node)
        .ok_or_else(|| missing(from_node))?;
    let target = grade_at(project, to)?
        .node(to_node)
        .ok_or_else(|| missing(to_node))?;
    if source.kind.kind() != target.kind.kind() {
        return Err(OpError::WrongNode {
            node: to_node.into(),
            kind: target.kind.kind().name(),
        }
        .into());
    }
    let params = source.kind.params();
    let clear = matches!(target.kind, NodeKind::Corrector(_));
    let mut steps = Steps::default();
    if clear {
        clear_optional(project, &mut steps, to, to_node)?;
    }
    steps.apply(project, set_params(to, to_node, params))?;
    Ok(steps.finish())
}

// SetNode merges settings. A replacement must also remove omitted fields
// and nested state from the old effect before copying the new settings.
fn clear_optional(
    project: &mut Project,
    steps: &mut Steps,
    grade: &Target,
    node: &str,
) -> Result<(), EditError> {
    let empty = serde_json::json!({"motion":null, "magic_mask":null, "effect":null});
    steps.apply(project, set_params(grade, node, empty))?;
    Ok(())
}

fn add_node(grade: &Target, node: Node, links: Vec<Link>) -> Op {
    Op::AddNode {
        grade: grade.clone(),
        node,
        index: None,
        links,
    }
}

fn set_params(grade: &Target, node: &str, params: serde_json::Value) -> Op {
    Op::SetNode {
        grade: grade.clone(),
        id: node.into(),
        label: None,
        enabled: None,
        locked: None,
        pos: None,
        params: Some(params),
    }
}

fn missing(node: &str) -> OpError {
    OpError::Missing {
        what: "node",
        id: node.into(),
    }
}

/// Why a change cannot be made to or about `node`, which is of the wrong kind.
fn wrong(g: &Grade, node: &str) -> OpError {
    let kind = match g.node(node) {
        Some(n) => n.kind.kind().name(),
        None if node == SOURCE => SOURCE,
        None => OUTPUT,
    };
    OpError::WrongNode {
        node: node.into(),
        kind,
    }
}

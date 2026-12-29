//! What the photo monitor shows of a photo other than its current version as it is
//! (`viewer.photo`): the whole canvas of its frame while the Photo page crops it, and a
//! comparison of it with a look before it, the photo's own file or another of its versions.
//!
//! A preset of the Photo page tried on the photo, as the pointer rests on its card, is drawn so
//! too: the photo as applying the preset would make it (`super::calls::previewed`).
//!
//! Each is the project made otherwise for the drawing alone, as a Live Preview is, and never
//! written: the current version with no crop, so that the crop box is drawn over the canvas that
//! the crop is a rectangle of; and the photo with another current version, or with a version
//! that changes nothing (Lightroom's Before). A comparison is drawn as the Color page draws its
//! own ([`clavilux_compose::wipe`]), the two pictures each drawn whole and fitted to the view by
//! its own shape: side by side, a split screen of two, or split down the middle by a horizontal
//! wipe with a line on it; the look before on the left, as Lightroom's Before/After Left/Right
//! lays them.

use std::sync::Arc;

use clavilux_compose::wipe::{Split, Style, Wipe, Wiper};
use clavilux_compose::{ComposeError, Target};
use clavilux_model::{Look, Project};
use serde::{Deserialize, Serialize};

/// What a photo is compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Before {
    /// The photo's own file as it is: upright, ungraded and whole (`"original"`).
    Original,
    /// One of its versions, by its place (`{"version": 0}`), drawn as it is.
    Version(usize),
}

/// How the two pictures of a comparison are laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Layout {
    /// Both over the whole view, the look before at the left of the middle and the photo at its
    /// right.
    Split,
    /// Each in a half of the view, the look before in the left one.
    SideBySide,
}

/// A comparison of the photo shown with a look before it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Compare {
    pub before: Before,
    pub layout: Layout,
}

/// A preset of the Photo page tried on the photo shown, as the pointer rests on its card: the
/// photo drawn as applying it would make it, the project not changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Tried {
    /// The id of the preset, as it was asked for.
    pub id: String,
    /// How much of it, from 0 to 100.
    pub amount: f64,
    /// The preset, read from the library before the photo is drawn with it; none until then.
    pub preset: Option<Arc<crate::photo_presets::Saved>>,
}

/// How the monitor shows its photo: as it is; uncropped, for the crop tool; compared; or with a
/// preset tried on it.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shows {
    pub hide_ants: bool,
    pub uncropped: bool,
    pub compare: Option<Compare>,
    pub tried: Option<Tried>,
}

/// The width of the line that a split is drawn with, in pixels of the view.
pub const SPLIT_LINE: f32 = 1.0;

/// `project` with the current version of photo `photo` uncropped: framed as it is but for its
/// crop. None where there is no such photo or it has no crop, which leaves it as it is.
#[must_use]
pub fn uncropped(project: &Project, photo: &str) -> Option<Project> {
    let at = project.photos.iter().position(|found| found.id == photo)?;
    let version = project.photos[at].version;
    project.photos[at]
        .versions
        .get(version)?
        .frame
        .crop
        .as_ref()?;
    let mut made = project.clone();
    made.photos[at].versions[version].frame.crop = None;
    Some(made)
}

/// Whether photo `photo` of `project` has the look `before`: a version of that place.
#[must_use]
pub fn has(project: &Project, photo: &str, before: Before) -> bool {
    project
        .photos
        .iter()
        .find(|found| found.id == photo)
        .is_some_and(|found| match before {
            Before::Original => true,
            Before::Version(version) => version < found.versions.len(),
        })
}

/// `project` with photo `photo` shown as `before`: its current version that other one, or one
/// that changes nothing of its own file. None where there is no such photo or version.
#[must_use]
pub fn before(project: &Project, photo: &str, before: Before) -> Option<Project> {
    if !has(project, photo, before) {
        return None;
    }
    let at = project.photos.iter().position(|found| found.id == photo)?;
    let mut made = project.clone();
    let into = &mut made.photos[at];
    match before {
        Before::Original => {
            let version = into.version;
            let look = into.versions.get_mut(version)?;
            *look = Look::new(std::mem::take(&mut look.name));
        }
        Before::Version(version) => into.version = version,
    }
    Some(made)
}

/// A project made otherwise, kept while the project that it was made of and what it was made
/// for stay the same: so that a picture drawn again (the view zoomed, a draft made sharp) does
/// not copy the project again.
pub struct Made<K> {
    made: Option<(Arc<Project>, K, Arc<Project>)>,
}

impl<K> Default for Made<K> {
    fn default() -> Self {
        Self { made: None }
    }
}

impl<K: PartialEq + Clone> Made<K> {
    /// `project` as `make` makes it for `key`; itself where `make` makes nothing.
    pub fn of(
        &mut self,
        project: &Arc<Project>,
        key: &K,
        make: impl FnOnce(&Project) -> Option<Project>,
    ) -> Arc<Project> {
        if let Some((base, made_for, made)) = &self.made {
            if Arc::ptr_eq(base, project) && made_for == key {
                return Arc::clone(made);
            }
        }
        let fresh = make(project).map_or_else(|| Arc::clone(project), Arc::new);
        self.made = Some((Arc::clone(project), key.clone(), Arc::clone(&fresh)));
        fresh
    }
}

/// Draw the comparison of `after` (the photo) with `before` into `out`, as `layout` lays them
/// out, each fitted by its own shape, black about them. A split fits each into a canvas of the
/// size of `out` first (`canvases`), then wipes from one to the other at the middle.
///
/// # Errors
/// The card was lost, or a canvas cannot be drawn into.
pub fn compose(
    wiper: &Wiper,
    layout: Layout,
    before: &Target,
    after: &Target,
    canvases: [&Target; 2],
    out: &Target,
) -> Result<(), ComposeError> {
    let alone = Split {
        selected: None,
        outline: false,
    };
    match layout {
        Layout::SideBySide => wiper.split(
            &[&**before.texture(), &**after.texture()],
            alone,
            out.texture(),
        ),
        Layout::Split => {
            wiper.split(&[&**before.texture()], alone, canvases[0].texture())?;
            wiper.split(&[&**after.texture()], alone, canvases[1].texture())?;
            // A on the left of an upright border: the look before.
            let middle = Wipe {
                style: Style::Horizontal,
                position: 0.5,
                border: SPLIT_LINE,
                ..Wipe::default()
            };
            wiper.wipe(
                canvases[0].texture(),
                canvases[1].texture(),
                &middle,
                out.texture(),
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clavilux_model::{Frame, Photo, Rect};
    use serde_json::json;

    fn project() -> Project {
        let mut project = Project::new();
        let mut photo = Photo::new("p1", "m1");
        photo.versions[0].frame = Frame {
            crop: Some(Rect {
                x: 10.0,
                y: 20.0,
                width: 30.0,
                height: 40.0,
            }),
            angle: 5.0,
            turns: 1,
            flip_horizontal: true,
            flip_vertical: false,
        };
        photo.versions[0].media = Some("m2".into());
        let mut second = photo.versions[0].clone();
        second.name = "Second".into();
        second.frame.crop = None;
        photo.versions.push(second);
        project.photos.push(photo.into());
        project
    }

    #[test]
    fn uncropped_is_the_current_version_framed_as_it_is_but_for_its_crop() {
        let project = project();
        let made = uncropped(&project, "p1").expect("it has a crop");
        let frame = &made.photos[0].versions[0].frame;
        assert_eq!(frame.crop, None);
        assert_eq!(
            (frame.angle, frame.turns, frame.flip_horizontal),
            (5.0, 1, true)
        );
        // Nothing else changes.
        let mut back = made.clone();
        back.photos[0].versions[0].frame.crop = project.photos[0].versions[0].frame.crop;
        assert_eq!(back, project);
        // No crop, or no photo: nothing to make.
        let mut second = project.clone();
        second.photos[0].version = 1;
        assert!(uncropped(&second, "p1").is_none());
        assert!(uncropped(&project, "p9").is_none());
    }

    #[test]
    fn a_look_before_is_another_version_or_one_that_changes_nothing_of_the_file() {
        let project = project();
        let original = before(&project, "p1", Before::Original).unwrap();
        let look = &original.photos[0].versions[0];
        assert_eq!(look, &Look::new(project.photos[0].versions[0].name.clone()));
        assert_eq!(look.media, None, "the photo's own file");
        assert_eq!(
            original.photos[0].versions[1],
            project.photos[0].versions[1]
        );
        let other = before(&project, "p1", Before::Version(1)).unwrap();
        assert_eq!(other.photos[0].version, 1);
        assert_eq!(other.photos[0].versions, project.photos[0].versions);
        assert!(has(&project, "p1", Before::Version(1)));
        assert!(!has(&project, "p1", Before::Version(2)));
        assert!(before(&project, "p1", Before::Version(2)).is_none());
        assert!(before(&project, "p9", Before::Original).is_none());
    }

    #[test]
    fn a_comparison_is_written_with_its_look_before_and_its_layout() {
        let split = Compare {
            before: Before::Original,
            layout: Layout::Split,
        };
        assert_eq!(
            serde_json::to_value(split).unwrap(),
            json!({"before": "original", "layout": "split"})
        );
        let read: Compare =
            serde_json::from_value(json!({"before": {"version": 2}, "layout": "side_by_side"}))
                .unwrap();
        assert_eq!(
            read,
            Compare {
                before: Before::Version(2),
                layout: Layout::SideBySide,
            }
        );
        for wrong in [
            json!({"before": "first", "layout": "split"}),
            json!({"before": {"version": -1}, "layout": "split"}),
            json!({"before": "original", "layout": "wipe"}),
            json!({"before": "original"}),
            json!({"before": "original", "layout": "split", "position": 0.5}),
        ] {
            assert!(
                serde_json::from_value::<Compare>(wrong.clone()).is_err(),
                "{wrong}"
            );
        }
    }

    #[test]
    fn a_project_made_otherwise_is_made_again_only_for_another_project_or_key() {
        let mut made = Made::<String>::default();
        let base = Arc::new(project());
        let mut times = 0;
        let mut uncrop = |project: &Project| {
            times += 1;
            uncropped(project, "p1")
        };
        let first = made.of(&base, &"p1".to_owned(), &mut uncrop);
        let again = made.of(&base, &"p1".to_owned(), &mut uncrop);
        assert!(Arc::ptr_eq(&first, &again));
        assert!(!Arc::ptr_eq(&first, &base));
        made.of(&Arc::new(project()), &"p1".to_owned(), &mut uncrop);
        made.of(&base, &"p2".to_owned(), &mut uncrop);
        assert_eq!(times, 3);
        // Where nothing is made, the project itself.
        let none = made.of(&base, &"p3".to_owned(), |_| None);
        assert!(Arc::ptr_eq(&none, &base));
    }
}

//! The operations on photos, their versions and the albums that they are kept in (see
//! [`crate::photo`]).
//!
//! A photo that is added with an empty id is given `p` and a number from `next_id`, and an
//! album `l` and a number, passing over the ids that photos or albums hold. One that is added
//! with an id keeps it, unless a photo or an album holds it, or it is of the shape of the ids
//! that the engine makes with a number that it has not made yet. The nodes of the grades of the
//! looks of a photo that is added, and of a look that is added, keep their ids, which are
//! checked so.
//!
//! Each operation names the things that it works on, and is refused whole where one of them is
//! not there; a list of photos names at least one, and each once.
//!
//! - `add_photos` puts photos in the list of the project, each at its `index` (at the end where
//!   there is none), and into the albums that it names, each at its `at`, one photo after
//!   another in their order, so that the place of each is where it is once those before it are
//!   in. Its inverse is `remove_photos` of them, the last first.
//! - `remove_photos` takes photos away from the project, one after another in their order, and
//!   out of every album that holds them. Its inverse is the `add_photos` of each, the last
//!   first, at the place that it was taken from in the list of the project and in each album.
//! - `set_photos` sets the rating, the flag, the label, the keywords, the title, the caption,
//!   when and where it was taken and the live video of each photo that it names, those that it
//!   gives; its inverse sets those back.
//! - A photo's live video, and that of a version, is media whose picture moves; the media that
//!   a version starts from is a still, whose picture its frame is of. Media that a photo uses
//!   so is not taken away (`in_use`).
//! - `set_photo_frame` sets the frame of the current version of a photo, whole.
//! - `set_photo_lens` sets the lens corrections of the current version of a photo, whole, or
//!   takes them away (`null`).
//! - `add_version`, `remove_version`, `set_version` and `choose_version` add a version of a
//!   photo, take one away, rename one, and choose the current one. The current version stays
//!   the current one where versions are added or taken away before it, and is not taken away.
//! - `add_album`, `remove_album`, `set_album` and `move_album` add an album, take one away with
//!   the albums inside it (their photos stay in the project), set its name or its photos whole,
//!   and move it, with the albums inside it, into another album or to the top level, and among
//!   the albums beside it there. Albums are placed by their parent and their place among the
//!   albums beside them, and kept in the order of their tree
//!   ([`crate::photo::order_albums`]), so that the list of albums is the same whenever the
//!   tree is: the inverse of `remove_album` is the `add_album` of the album at its place, with
//!   the albums that were inside it (`descendants`); that of `move_album` moves it back to its
//!   parent and its place there. `put_photos`, `take_photos` and `move_photos` put photos into
//!   an album, take them out of it, and move them within it; each is done as the `set_album` of
//!   the photos that the album then holds, and taken back by the one of those that it held.

use std::collections::{HashMap, HashSet};

use super::grade::check_ids;
use super::{
    missing, place, range, taken, AlbumPlace, Counter, Op, OpError, PhotoChange, PhotoPlace,
};
use crate::grade::check_label;
use crate::layers;
use crate::photo::{
    self, album_depth, album_sibling_index, album_subtree_end, order_albums, Album, Frame, Look,
    Photo, MOST_ALBUM_DEPTH, MOST_STARS,
};
use crate::photo_effects::Effects;
use crate::photo_preset::AppliedPreset;
use crate::project::{Id, Project};
use crate::Shared;

/// Where the photo `id` is in the list of the project.
pub(super) fn photo_at(project: &Project, id: &str) -> Result<usize, OpError> {
    project
        .photos
        .iter()
        .position(|p| p.id == id)
        .ok_or_else(|| missing("photo", id))
}

/// Where the album `id` is in the list of the project.
pub(super) fn album_at(project: &Project, id: &str) -> Result<usize, OpError> {
    project
        .albums
        .iter()
        .position(|a| a.id == id)
        .ok_or_else(|| missing("album", id))
}

/// The size of the upright picture of the media `id` of a photo, which is a still.
fn picture_of(project: &Project, id: &str) -> Result<(u32, u32), OpError> {
    let media = project
        .media
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    photo::upright_still(media).ok_or(range("photo_media"))
}

/// Check that the media `id` of the project is one whose picture moves, as the live part of a
/// live photo is: a video, not a still.
fn moving_picture(project: &Project, id: &str) -> Result<(), OpError> {
    let media = project
        .media
        .iter()
        .find(|m| m.id == id)
        .ok_or_else(|| missing("media", id))?;
    match &media.facts.video {
        Some(video) if !video.still => Ok(()),
        _ => Err(range("live_video")),
    }
}

/// The size of the upright picture that a look of a photo of the still `media` starts from:
/// that of its own media, where it has one; grown by the rows that the legs of its reshape layer
/// add at its bottom ([`layers::growth`]), which its frame may reach into.
fn picture_of_look(project: &Project, look: &Look, media: &str) -> Result<(u32, u32), OpError> {
    let (width, height) = picture_of(project, look.media.as_deref().unwrap_or(media))?;
    Ok((width, height.saturating_add(layers::growth(look))))
}

/// Check a look of a photo of the still `media`: its name, the still that it starts from where
/// it has one, its live video where it has one, its grade, whose links are in order, its stack of
/// layers ([`layers::check_stack`]), the hash of its selection, its effects, and its frame, of its
/// picture as the legs grow it.
pub(super) fn check_look(project: &Project, look: &Look, media: &str) -> Result<(), OpError> {
    check_label(&look.name)?;
    let (width, height) = picture_of_look(project, look, media)?;
    if let Some(live) = &look.live_video {
        moving_picture(project, live)?;
    }
    look.grade.check()?;
    photo::check_grade(&look.grade)?;
    if let Some(preset) = &look.preset {
        preset.check()?;
    }
    if look.raw.as_ref().is_some_and(|raw| !raw.valid()) {
        return Err(range("raw"));
    }
    if let Some(lens) = &look.lens {
        lens.check()?;
    }
    layers::check_stack(&look.layers)?;
    if let Some(selection) = &look.selection {
        selection.mask.check()?;
    }
    if let Some(effects) = &look.effects {
        effects.check()?;
    }
    look.frame.check(width, height)
}

/// Put the links of the grade of `look`, of the grade of the look of its last preset, and of the
/// grades of its adjustment layers in the order of their inputs, and check the ids of the nodes
/// of each (see [`check_ids`]) and of its layers, as ids given are; and keep effects of no group
/// as none.
fn sort_and_check_ids(counter: &Counter, look: &mut Look) -> Result<(), OpError> {
    for layer in &look.layers {
        counter.check(&layer.id)?;
    }
    look.grade.sort_links();
    check_ids(counter, &look.grade)?;
    if let Some(preset) = &mut look.preset {
        preset.look.sort_links();
        if let Some(grade) = &preset.look.grade {
            check_ids(counter, grade)?;
        }
    }
    for grade in layers::adjust_grades_mut(look) {
        grade.sort_links();
        check_ids(counter, grade)?;
    }
    if look.effects.as_ref().is_some_and(Effects::is_empty) {
        look.effects = None;
    }
    Ok(())
}

/// Check a photo but for its id and the ids of its nodes: its media is a still of the project,
/// its live video one whose picture moves, it has a version at least and the current one is
/// among them, its rating is of 0 to 5 stars, what is written of it is within its bounds, and
/// each of its looks is one of its picture.
pub(super) fn check_photo(project: &Project, photo: &Photo) -> Result<(), OpError> {
    picture_of(project, &photo.media)?;
    if let Some(live) = &photo.live_video {
        moving_picture(project, live)?;
    }
    if photo.current().is_none() {
        return Err(range("versions"));
    }
    if photo.rating > MOST_STARS {
        return Err(range("rating"));
    }
    photo.check_details()?;
    for look in &photo.versions {
        check_look(project, look, &photo.media)?;
    }
    Ok(())
}

/// Whether the photo uses the media `id`: as what it is of, as its live video, or as what a
/// version of it starts from or plays.
pub(super) fn uses_media(photo: &Photo, id: &str) -> bool {
    photo.media == id
        || photo.live_video.as_deref() == Some(id)
        || photo
            .versions
            .iter()
            .any(|look| look.media.as_deref() == Some(id) || look.live_video.as_deref() == Some(id))
}

/// Check the photos of an album, given whole: each is a photo of `photos`, and each is there
/// once.
pub(super) fn check_album_photos(album: &[Id], photos: &HashSet<&str>) -> Result<(), OpError> {
    let mut seen = HashSet::new();
    for id in album {
        if !photos.contains(id.as_str()) {
            return Err(missing("photo", id));
        }
        if !seen.insert(id.as_str()) {
            return Err(range("album_photos"));
        }
    }
    Ok(())
}

/// The ids of the photos of the project.
fn ids_of(project: &Project) -> HashSet<&str> {
    project.photos.iter().map(|p| p.id.as_str()).collect()
}

/// Check that a list of photos names one at least, each once, and each a photo of the project.
fn named_once(project: &Project, photos: &[Id]) -> Result<(), OpError> {
    if photos.is_empty() {
        return Err(range("photos"));
    }
    let there = ids_of(project);
    let mut seen = HashSet::new();
    for id in photos {
        if !there.contains(id.as_str()) {
            return Err(missing("photo", id));
        }
        if !seen.insert(id.as_str()) {
            return Err(range("photos"));
        }
    }
    Ok(())
}

pub(super) fn add_photos(
    project: &mut Project,
    mut photos: Vec<PhotoPlace>,
) -> Result<Op, OpError> {
    if photos.is_empty() {
        return Err(range("photos"));
    }
    let mut counter = Counter::of(project);
    let mut held: HashSet<Id> = project.photos.iter().map(|p| p.id.clone()).collect();
    for placed in &photos {
        let id = &placed.photo.id;
        if !id.is_empty() {
            if !held.insert(id.clone()) {
                return Err(taken("photo", id));
            }
            counter.check(id)?;
        }
    }
    // Each is checked where it goes in the lists as they are once those before it are in.
    let mut album_lens: Vec<usize> = project.albums.iter().map(|a| a.photos.len()).collect();
    for (len, placed) in (project.photos.len()..).zip(photos.iter_mut()) {
        for look in &mut placed.photo.versions {
            sort_and_check_ids(&counter, look)?;
        }
        check_photo(project, &placed.photo)?;
        place(placed.index, len)?;
        let mut albums = HashSet::new();
        for AlbumPlace { album, at } in &placed.albums {
            let a = album_at(project, album)?;
            if !albums.insert(a) {
                return Err(range("album_photos"));
            }
            place(*at, album_lens[a])?;
            album_lens[a] += 1;
        }
    }
    for placed in &mut photos {
        if placed.photo.id.is_empty() {
            placed.photo.id = counter.make('p', |id| held.contains(id))?;
            held.insert(placed.photo.id.clone());
        }
    }
    let mut ids = Vec::with_capacity(photos.len());
    for placed in photos {
        let id = placed.photo.id.clone();
        for AlbumPlace { album, at } in placed.albums {
            let a = album_at(project, &album).expect("an album that was checked is there");
            let list = &mut project.albums[a].photos;
            list.insert(at.unwrap_or(list.len()), id.clone());
        }
        let at = placed.index.unwrap_or(project.photos.len());
        project.photos.insert(at, Shared::new(placed.photo));
        ids.push(id);
    }
    project.next_id = counter.next;
    ids.reverse();
    Ok(Op::RemovePhotos { photos: ids })
}

/// The photos `ids` as `add_photos` puts them back once `remove_photos` has taken them away in
/// that order: each with the place that it is taken from in the list of the project and in each
/// album that holds it, as the list is once those before it are taken away; the last first.
/// None where a photo is not there.
fn placed(project: &Project, ids: &[Id]) -> Option<Vec<PhotoPlace>> {
    let mut order: Vec<&str> = project.photos.iter().map(|p| p.id.as_str()).collect();
    let mut lists: Vec<Vec<&str>> = project
        .albums
        .iter()
        .map(|a| a.photos.iter().map(String::as_str).collect())
        .collect();
    let mut placed = Vec::with_capacity(ids.len());
    for id in ids {
        let index = order.iter().position(|p| p == id)?;
        order.remove(index);
        let mut albums = vec![];
        for (album, list) in project.albums.iter().zip(&mut lists) {
            if let Some(at) = list.iter().position(|p| p == id) {
                list.remove(at);
                albums.push(AlbumPlace {
                    album: album.id.clone(),
                    at: Some(at),
                });
            }
        }
        let photo = Photo::clone(project.photos.iter().find(|p| p.id == *id)?);
        placed.push(PhotoPlace {
            photo,
            index: Some(index),
            albums,
        });
    }
    placed.reverse();
    Some(placed)
}

pub(super) fn remove_photos(project: &mut Project, photos: &[Id]) -> Result<Op, OpError> {
    named_once(project, photos)?;
    let back = placed(project, photos).expect("the photos that were checked are there");
    let gone: HashSet<&str> = photos.iter().map(String::as_str).collect();
    project.photos.retain(|p| !gone.contains(p.id.as_str()));
    for album in &mut project.albums {
        album.photos.retain(|p| !gone.contains(p.as_str()));
    }
    Ok(Op::AddPhotos { photos: back })
}

/// Check what a change of a photo sets, each setting that it gives within its bounds: the
/// rating, the keywords, the title, the caption, when and where it was taken, and the live
/// video, media whose picture moves.
fn check_change(project: &Project, change: &PhotoChange) -> Result<(), OpError> {
    if change.rating.is_some_and(|stars| stars > MOST_STARS) {
        return Err(range("rating"));
    }
    if let Some(keywords) = &change.keywords {
        photo::check_keywords(keywords)?;
    }
    if let Some(title) = &change.title {
        photo::check_title(title)?;
    }
    if let Some(caption) = &change.caption {
        photo::check_caption(caption)?;
    }
    if let Some(Some(time)) = &change.time {
        time.check()?;
    }
    if let Some(Some(place)) = &change.place {
        place.check()?;
    }
    if let Some(Some(live)) = &change.live_video {
        moving_picture(project, live)?;
    }
    Ok(())
}

pub(super) fn set_photos(project: &mut Project, photos: Vec<PhotoChange>) -> Result<Op, OpError> {
    let ids: Vec<Id> = photos.iter().map(|change| change.id.clone()).collect();
    named_once(project, &ids)?;
    for change in &photos {
        check_change(project, change)?;
    }
    let mut back = Vec::with_capacity(photos.len());
    for change in photos {
        let at = photo_at(project, &change.id).expect("a photo that was checked is there");
        let photo = &mut project.photos[at];
        back.push(PhotoChange {
            rating: change
                .rating
                .map(|stars| std::mem::replace(&mut photo.rating, stars)),
            flag: change
                .flag
                .map(|flag| std::mem::replace(&mut photo.flag, flag)),
            label: change
                .label
                .map(|label| std::mem::replace(&mut photo.label, label)),
            keywords: change
                .keywords
                .map(|keywords| std::mem::replace(&mut photo.keywords, keywords)),
            title: change
                .title
                .map(|title| std::mem::replace(&mut photo.title, title)),
            caption: change
                .caption
                .map(|caption| std::mem::replace(&mut photo.caption, caption)),
            time: change
                .time
                .map(|time| std::mem::replace(&mut photo.time, time)),
            place: change
                .place
                .map(|place| std::mem::replace(&mut photo.place, place)),
            live_video: change
                .live_video
                .map(|live| std::mem::replace(&mut photo.live_video, live)),
            id: change.id,
        });
    }
    Ok(Op::SetPhotos { photos: back })
}

pub(super) fn set_photo_frame(
    project: &mut Project,
    id: &str,
    frame: Frame,
) -> Result<Op, OpError> {
    let at = photo_at(project, id)?;
    let photo = &project.photos[at];
    let current = photo.current().ok_or(range("versions"))?;
    let (width, height) = picture_of_look(project, current, &photo.media)?;
    frame.check(width, height)?;
    let look = project.photos[at].current_mut().ok_or(range("versions"))?;
    let old = std::mem::replace(&mut look.frame, frame);
    Ok(Op::SetPhotoFrame {
        photo: id.into(),
        frame: old,
    })
}

/// Set the lens corrections of the current version of photo `id`, whole, or take them away
/// (`None`); its inverse sets them back.
pub(super) fn set_photo_lens(
    project: &mut Project,
    id: &str,
    lens: Option<crate::lens::Lens>,
) -> Result<Op, OpError> {
    let at = photo_at(project, id)?;
    if let Some(lens) = &lens {
        lens.check()?;
    }
    let look = project.photos[at].current_mut().ok_or(range("versions"))?;
    let old = std::mem::replace(&mut look.lens, lens);
    Ok(Op::SetPhotoLens {
        photo: id.into(),
        lens: old,
    })
}

/// The name of a new version of `photo` that copies its current one: `Version` and the number
/// after the count of its versions, or the first number after it that no version is named by.
fn new_version_name(photo: &Photo) -> String {
    let mut number = photo.versions.len() + 1;
    loop {
        let name = format!("Version {number}");
        if photo.versions.iter().all(|look| look.name != name) {
            return name;
        }
        number += 1;
    }
}

pub(super) fn add_version(
    project: &mut Project,
    id: &str,
    look: Option<Look>,
    index: Option<usize>,
) -> Result<Op, OpError> {
    let p = photo_at(project, id)?;
    let photo = &project.photos[p];
    let at = place(index, photo.versions.len())?;
    let look = match look {
        Some(mut look) => {
            sort_and_check_ids(&Counter::of(project), &mut look)?;
            check_look(project, &look, &photo.media)?;
            look
        }
        None => Look {
            name: new_version_name(photo),
            ..photo.current().ok_or(range("versions"))?.clone()
        },
    };
    let photo = &mut project.photos[p];
    photo.versions.insert(at, look);
    if at <= photo.version {
        photo.version += 1;
    }
    Ok(Op::RemoveVersion {
        photo: id.into(),
        index: at,
    })
}

/// The place of the photo `id` in the list of the project, which has a version `index`.
fn version_at(project: &Project, id: &str, index: usize) -> Result<usize, OpError> {
    let p = photo_at(project, id)?;
    let len = project.photos[p].versions.len();
    if index < len {
        Ok(p)
    } else {
        Err(OpError::OutOfList { at: index, len })
    }
}

pub(super) fn remove_version(project: &mut Project, id: &str, index: usize) -> Result<Op, OpError> {
    let p = version_at(project, id, index)?;
    let photo = &mut project.photos[p];
    if index == photo.version {
        return Err(range("version"));
    }
    let look = photo.versions.remove(index);
    if index < photo.version {
        photo.version -= 1;
    }
    Ok(Op::AddVersion {
        photo: id.into(),
        look: Some(look),
        index: Some(index),
    })
}

/// What `set_version` changes of a version: each field that is given.
#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) struct VersionChange {
    pub(super) name: Option<String>,
    pub(super) media: Option<Option<Id>>,
    pub(super) live_video: Option<Option<Id>>,
    pub(super) preset: Option<Option<AppliedPreset>>,
}

/// Set what is given of a version: its name, the still that it starts from (its frame is
/// checked to be one of that picture, and a version with a layer beside the grade layer or a
/// selection keeps its own), the live video that it plays, and the last preset applied to it
/// (checked, the ids of the nodes of its look as the ids of a grade put in whole are).
pub(super) fn set_version(
    project: &mut Project,
    id: &str,
    index: usize,
    change: VersionChange,
) -> Result<Op, OpError> {
    let VersionChange {
        name,
        media,
        live_video,
        mut preset,
    } = change;
    let p = version_at(project, id, index)?;
    if let Some(name) = &name {
        check_label(name)?;
    }
    if let Some(Some(preset)) = &mut preset {
        preset.look.sort_links();
        if let Some(grade) = &preset.look.grade {
            check_ids(&Counter::of(project), grade)?;
        }
        preset.check()?;
    }
    let photo = &project.photos[p];
    let mut look = photo.versions[index].clone();
    if let Some(media) = &media {
        // Its layers and its selection are of the size of the still that it starts from.
        if look.media != *media && layers::tied_to_picture(&look) {
            return Err(range("layer_media"));
        }
        look.media.clone_from(media);
        let (width, height) = picture_of_look(project, &look, &photo.media)?;
        look.frame.check(width, height)?;
    }
    if let Some(Some(live)) = &live_video {
        moving_picture(project, live)?;
    }
    let look = &mut project.photos[p].versions[index];
    Ok(Op::SetVersion {
        photo: id.into(),
        index,
        name: name.map(|name| std::mem::replace(&mut look.name, name)),
        media: media.map(|media| std::mem::replace(&mut look.media, media)),
        live_video: live_video.map(|live| std::mem::replace(&mut look.live_video, live)),
        preset: preset.map(|preset| std::mem::replace(&mut look.preset, preset)),
    })
}

pub(super) fn choose_version(project: &mut Project, id: &str, index: usize) -> Result<Op, OpError> {
    let p = version_at(project, id, index)?;
    let old = std::mem::replace(&mut project.photos[p].version, index);
    Ok(Op::ChooseVersion {
        photo: id.into(),
        index: old,
    })
}

/// How many albums are inside `parent` (at the top level where it is none), but the album
/// `but`.
fn albums_beside(albums: &[Album], parent: Option<&str>, but: Option<&str>) -> usize {
    albums
        .iter()
        .filter(|a| a.parent.as_deref() == parent && Some(a.id.as_str()) != but)
        .count()
}

/// The place in `albums` that an album is put at to be at `index` among the albums inside
/// `parent`: that of the album there now, or the end where there is none. The albums are then
/// put in the order of their tree.
fn flat_place(albums: &[Album], parent: Option<&str>, index: usize) -> usize {
    albums
        .iter()
        .enumerate()
        .filter(|(_, a)| a.parent.as_deref() == parent)
        .nth(index)
        .map_or(albums.len(), |(at, _)| at)
}

/// How many levels the albums of `tree` are, an album and the albums inside it in the order
/// of their tree: 1 for an album with none inside it.
fn tree_height(tree: &[Album]) -> usize {
    let mut levels: HashMap<&str, usize> = HashMap::new();
    let mut most = 0;
    for (k, album) in tree.iter().enumerate() {
        let level = if k == 0 {
            1
        } else {
            album
                .parent
                .as_deref()
                .and_then(|parent| levels.get(parent))
                .map_or(1, |level| level + 1)
        };
        levels.insert(album.id.as_str(), level);
        most = most.max(level);
    }
    most
}

/// The level of the album `parent` of the project, 0 for the top level.
fn level_of(project: &Project, parent: Option<&str>) -> usize {
    parent.map_or(0, |parent| {
        album_depth(&project.albums, parent).unwrap_or(MOST_ALBUM_DEPTH)
    })
}

/// Put `tree` into the albums of the project at `at` of the list, and put the albums in the
/// order of their tree.
fn put_tree(project: &mut Project, at: usize, tree: Vec<Album>) {
    let rest = project.albums.split_off(at);
    project.albums.extend(tree);
    project.albums.extend(rest);
    order_albums(&mut project.albums);
}

pub(super) fn add_album(
    project: &mut Project,
    mut album: Album,
    index: Option<usize>,
    descendants: Vec<Album>,
) -> Result<Op, OpError> {
    if let Some(parent) = &album.parent {
        album_at(project, parent)?;
    }
    let beside = albums_beside(&project.albums, album.parent.as_deref(), None);
    let at = place(index, beside)?;
    let held = |id: &str| project.albums.iter().any(|a| a.id == id);
    let mut counter = Counter::of(project);
    if album.id.is_empty() {
        // An album inside it would have nothing to name it by.
        if !descendants.is_empty() {
            return Err(range("album_descendants"));
        }
        album.id = counter.make('l', held)?;
    } else if held(&album.id) {
        return Err(taken("album", &album.id));
    } else {
        counter.check(&album.id)?;
    }
    check_label(&album.name)?;
    let photos = ids_of(project);
    check_album_photos(&album.photos, &photos)?;
    let top = level_of(project, album.parent.as_deref()) + 1;
    if top > MOST_ALBUM_DEPTH {
        return Err(range("album_depth"));
    }
    // Each album inside it is inside it or inside one before it, by its id, at a level below.
    let mut levels: HashMap<&str, usize> = HashMap::from([(album.id.as_str(), top)]);
    for inside in &descendants {
        let level = match inside
            .parent
            .as_deref()
            .and_then(|parent| levels.get(parent))
        {
            Some(&level) if !inside.id.is_empty() => level + 1,
            _ => return Err(range("album_descendants")),
        };
        if held(&inside.id) || levels.contains_key(inside.id.as_str()) {
            return Err(taken("album", &inside.id));
        }
        counter.check(&inside.id)?;
        check_label(&inside.name)?;
        check_album_photos(&inside.photos, &photos)?;
        if level > MOST_ALBUM_DEPTH {
            return Err(range("album_depth"));
        }
        levels.insert(inside.id.as_str(), level);
    }
    drop(levels);
    drop(photos);
    let id = album.id.clone();
    let flat = flat_place(&project.albums, album.parent.as_deref(), at);
    let tree = std::iter::once(album).chain(descendants).collect();
    put_tree(project, flat, tree);
    project.next_id = counter.next;
    Ok(Op::RemoveAlbum { id })
}

pub(super) fn remove_album(project: &mut Project, id: &str) -> Result<Op, OpError> {
    let at = album_at(project, id)?;
    let end = album_subtree_end(&project.albums, at);
    let index = album_sibling_index(&project.albums, at);
    let mut gone: Vec<Album> = project.albums.drain(at..end).collect();
    let album = gone.remove(0);
    Ok(Op::AddAlbum {
        album,
        index: Some(index),
        descendants: gone,
    })
}

pub(super) fn set_album(
    project: &mut Project,
    id: &str,
    name: Option<String>,
    photos: Option<Vec<Id>>,
) -> Result<Op, OpError> {
    let at = album_at(project, id)?;
    if let Some(name) = &name {
        check_label(name)?;
    }
    if let Some(photos) = &photos {
        check_album_photos(photos, &ids_of(project))?;
    }
    let album = &mut project.albums[at];
    Ok(Op::SetAlbum {
        id: id.into(),
        name: name.map(|name| std::mem::replace(&mut album.name, name)),
        photos: photos.map(|photos| std::mem::replace(&mut album.photos, photos)),
    })
}

#[allow(clippy::option_option, reason = "left out and null are told apart")]
pub(super) fn move_album(
    project: &mut Project,
    id: &str,
    parent: Option<Option<Id>>,
    index: usize,
) -> Result<Op, OpError> {
    let at = album_at(project, id)?;
    let end = album_subtree_end(&project.albums, at);
    let old_parent = project.albums[at].parent.clone();
    let old_index = album_sibling_index(&project.albums, at);
    let new_parent = parent.clone().unwrap_or_else(|| old_parent.clone());
    if let Some(into) = &new_parent {
        let into = album_at(project, into)?;
        if (at..end).contains(&into) {
            return Err(range("album_cycle"));
        }
    }
    let top = level_of(project, new_parent.as_deref());
    if top + tree_height(&project.albums[at..end]) > MOST_ALBUM_DEPTH {
        return Err(range("album_depth"));
    }
    let beside = albums_beside(&project.albums, new_parent.as_deref(), Some(id));
    if index > beside || (new_parent == old_parent && index == old_index) {
        return Err(range("album index"));
    }
    let mut tree: Vec<Album> = project.albums.drain(at..end).collect();
    tree[0].parent.clone_from(&new_parent);
    let flat = flat_place(&project.albums, new_parent.as_deref(), index);
    put_tree(project, flat, tree);
    Ok(Op::MoveAlbum {
        id: id.into(),
        parent: parent.map(|_| old_parent),
        index: old_index,
    })
}

/// The `set_album` that puts back the photos that the album at `at` held, `old`.
fn photos_back(project: &Project, at: usize, old: Vec<Id>) -> Op {
    Op::SetAlbum {
        id: project.albums[at].id.clone(),
        name: None,
        photos: Some(old),
    }
}

pub(super) fn put_photos(
    project: &mut Project,
    album: &str,
    photos: Vec<Id>,
    at: Option<usize>,
) -> Result<Op, OpError> {
    let a = album_at(project, album)?;
    named_once(project, &photos)?;
    let list = &project.albums[a].photos;
    if photos.iter().any(|id| list.contains(id)) {
        return Err(range("album_photos"));
    }
    let to = place(at, list.len())?;
    let old = list.clone();
    let list = &mut project.albums[a].photos;
    for (k, id) in photos.into_iter().enumerate() {
        list.insert(to + k, id);
    }
    Ok(photos_back(project, a, old))
}

/// Check that a list of photos names one at least, each once, and each a photo that `list`
/// holds.
fn held_once(list: &[Id], photos: &[Id]) -> Result<(), OpError> {
    if photos.is_empty() {
        return Err(range("photos"));
    }
    let mut seen = HashSet::new();
    for id in photos {
        if !seen.insert(id.as_str()) {
            return Err(range("photos"));
        }
        if !list.contains(id) {
            return Err(range("album_photos"));
        }
    }
    Ok(())
}

pub(super) fn take_photos(
    project: &mut Project,
    album: &str,
    photos: &[Id],
) -> Result<Op, OpError> {
    let a = album_at(project, album)?;
    held_once(&project.albums[a].photos, photos)?;
    let old = project.albums[a].photos.clone();
    project.albums[a].photos.retain(|id| !photos.contains(id));
    Ok(photos_back(project, a, old))
}

pub(super) fn move_photos(
    project: &mut Project,
    album: &str,
    photos: Vec<Id>,
    at: usize,
) -> Result<Op, OpError> {
    let a = album_at(project, album)?;
    held_once(&project.albums[a].photos, &photos)?;
    let old = project.albums[a].photos.clone();
    let mut rest: Vec<Id> = old
        .iter()
        .filter(|id| !photos.contains(id))
        .cloned()
        .collect();
    let to = place(Some(at), rest.len())?;
    for (k, id) in photos.into_iter().enumerate() {
        rest.insert(to + k, id);
    }
    project.albums[a].photos = rest;
    Ok(photos_back(project, a, old))
}

/// The operation that adds back what `inverse` takes away, as the thing is in the project: the
/// photos, the album or the version.
pub(super) fn added(project: &Project, inverse: &Op) -> Option<Op> {
    match inverse {
        Op::RemovePhotos { photos } => Some(Op::AddPhotos {
            photos: placed(project, photos)?,
        }),
        Op::RemoveAlbum { id } => {
            let at = album_at(project, id).ok()?;
            let end = album_subtree_end(&project.albums, at);
            Some(Op::AddAlbum {
                album: project.albums[at].clone(),
                index: Some(album_sibling_index(&project.albums, at)),
                descendants: project.albums[at + 1..end].to_vec(),
            })
        }
        Op::RemoveVersion { photo, index } => {
            let at = photo_at(project, photo).ok()?;
            Some(Op::AddVersion {
                photo: photo.clone(),
                look: Some(project.photos[at].versions.get(*index)?.clone()),
                index: Some(*index),
            })
        }
        _ => None,
    }
}

/// An operation on the photos of an album as it was done: the `set_album` of the photos that
/// the album holds after it, which its inverse, the `set_album` of those that it held, is taken
/// back by.
///
/// # Panics
/// If the album is not in the project, which would be a bug.
pub(super) fn done(project: &Project, op: Op) -> Op {
    match op {
        Op::PutPhotos { album, .. }
        | Op::TakePhotos { album, .. }
        | Op::MovePhotos { album, .. } => {
            let at = album_at(project, &album).expect("an album that was changed is there");
            Op::SetAlbum {
                id: album,
                name: None,
                photos: Some(project.albums[at].photos.clone()),
            }
        }
        op => op,
    }
}

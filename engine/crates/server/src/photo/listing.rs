//! `photos.list` (photo spec §15): the albums of the project as a tree, and its photos (all of
//! them, or those of an album, in its order) a page at a time, each with what the agent tells of
//! it: the file and the size of its current version as it is shown, its rating, flag and label,
//! its versions, how many layers it has, whether it was edited and whether it has a selection.
//! The project is read by the pointer that it is shared by, and only the rows of a page are
//! written; nothing of it changes.

use std::collections::HashMap;

use columbina_model::layers::LayerContent;
use columbina_model::{Look, Media, Photo, Project, Shared};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use super::draw::upright_of;
use super::geometry::Framing;
use crate::rpc::{self, Fault};
use crate::session::{self, Connection, Engine, Kind, Reply};

/// The rows of a page whose `limit` is left out.
pub const LIMIT: usize = 100;

/// The most rows of a page.
pub const MOST: usize = 500;

/// Whether `method` is one of this module's: `photos.list`.
pub fn is_method(method: &str) -> bool {
    method == "photos.list"
}

/// The params of `photos.list`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Asked {
    /// The album whose photos are listed; none (or `null`) for every photo of the project.
    #[serde(default)]
    pub album: Option<String>,
    /// The place of the first row of the page among the photos listed.
    #[serde(default)]
    pub offset: usize,
    /// How many rows the page has at most ([`LIMIT`] where it is left out, at most [`MOST`]).
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Whether `look` changes its picture: anything of it but its name, the still that it starts
/// from, its live video and the mark of generated pixels set.
fn edited(look: &Look) -> bool {
    let plain = Look {
        name: look.name.clone(),
        media: look.media.clone(),
        live_video: look.live_video.clone(),
        generated: look.generated,
        ..Look::new(String::new())
    };
    *look != plain
}

/// The size of the photo of `look`, a version of a still of `media`, as it is shown (its output
/// pixels): the picture as the facts of the media say, grown as its stack grows it, framed. Of
/// media that says no size, nothing.
fn output_size(media: &Media, look: &Look) -> (u32, u32) {
    let Some(video) = media
        .facts
        .video
        .as_ref()
        .filter(|video| video.width > 0 && video.height > 0)
    else {
        return (0, 0);
    };
    let upright = upright_of(media);
    let grown = super::stack::canvas_size((video.width, video.height), upright, look);
    Framing::new(grown, upright, &look.frame).output
}

/// A photo as `photos.list` tells it.
fn row(project: &Project, photo: &Photo) -> Value {
    let look = photo.current();
    let drawn = look
        .and_then(|look| look.media.as_deref())
        .unwrap_or(&photo.media);
    let media = project.media.iter().find(|media| media.id == drawn);
    let (width, height) = if let (Some(media), Some(look)) = (media, look) {
        output_size(media, look)
    } else {
        (0, 0)
    };
    let layers = look.map_or(0, |look| {
        look.layers
            .iter()
            .filter(|layer| !matches!(layer.content, LayerContent::Grade))
            .count()
    });
    json!({
        "id": photo.id,
        "media": drawn,
        "file": media.map_or("", |media| media.path.as_str()),
        "width": width,
        "height": height,
        "rating": photo.rating,
        "flag": photo.flag,
        "label": photo.label,
        "version": photo.version,
        "versions": photo.versions.len(),
        "layers": layers,
        "edited": look.is_some_and(edited),
        "selection": look.is_some_and(|look| look.selection.is_some()),
    })
}

/// What `photos.list` answers of `project` for `asked`.
///
/// # Errors
/// There is no such album (`-32602`, `missing`).
pub fn listed(project: &Project, asked: &Asked) -> Result<Value, Fault> {
    let photos: Vec<&Shared<Photo>> = if let Some(album) = &asked.album {
        let found = project
            .albums
            .iter()
            .find(|found| found.id == *album)
            .ok_or_else(|| {
                Fault::params(format!("there is no album {album} in the project"))
                    .with_data(json!({"reason": "missing", "album": album}))
            })?;
        let by_id: HashMap<&str, &Shared<Photo>> = project
            .photos
            .iter()
            .map(|photo| (photo.id.as_str(), photo))
            .collect();
        found
            .photos
            .iter()
            .filter_map(|id| by_id.get(id.as_str()).copied())
            .collect()
    } else {
        project.photos.iter().collect()
    };
    let limit = asked.limit.unwrap_or(LIMIT).min(MOST);
    let page: Vec<Value> = photos
        .iter()
        .skip(asked.offset)
        .take(limit)
        .map(|photo| row(project, photo))
        .collect();
    Ok(json!({
        "albums": project.albums,
        "photos": page,
        "total": photos.len(),
        "offset": asked.offset,
    }))
}

/// `photos.list`.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    _kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    let takes = r#"{"album"?: "l1" or null, "offset"?: 0, "limit"?: 100} (optional)"#;
    let asked: Asked = if params.is_some_and(|params| params.get().trim() != "null") {
        rpc::params(method, takes, params)?
    } else {
        Asked::default()
    };
    let project = session::snapshot(engine).await;
    let answer = listed(&project, &asked)?;
    Ok(match connection.queue(rpc::result_line(id, &answer)) {
        Ok(()) => Reply::Queued,
        Err(refused) => Reply::Refused(refused),
    })
}

#[cfg(test)]
mod tests {
    //! `photos.list` held to photo spec §15. No bound here is a guess.

    use std::path::Path;

    use columbina_model::{Album, Photo, Project};
    use serde_json::{json, Value};

    use super::{listed, Asked, MOST};

    /// The sample project with a still `m9` of 64 × 48 and `count` photos of it, `p1` on, and an
    /// album `l1` of `p3` and `p1`.
    fn library(count: usize) -> Project {
        let mut project = crate::photo::tests::project(Path::new("still.png"), (64, 48), 0, false);
        for number in 2..=count {
            project
                .photos
                .push(Photo::new(format!("p{number}"), "m9").into());
        }
        project.albums.push(Album {
            id: "l1".into(),
            name: "Trip".into(),
            parent: None,
            photos: vec!["p3".into(), "p1".into()],
        });
        project
    }

    fn ids(answer: &Value) -> Vec<Value> {
        answer["photos"]
            .as_array()
            .unwrap()
            .iter()
            .map(|row| row["id"].clone())
            .collect()
    }

    #[test]
    fn a_page_of_photos_is_told_from_its_offset_with_the_count_of_them_all() {
        let project = library(5);
        let asked = Asked {
            offset: 1,
            limit: Some(2),
            ..Asked::default()
        };
        let answer = listed(&project, &asked).unwrap();
        assert_eq!(answer["total"], json!(5));
        assert_eq!(answer["offset"], json!(1));
        assert_eq!(ids(&answer), [json!("p2"), json!("p3")]);
        assert_eq!(
            answer["albums"],
            json!([{"id": "l1", "name": "Trip", "photos": ["p3", "p1"]}])
        );
    }

    #[test]
    fn the_photos_of_an_album_are_told_in_its_order() {
        let project = library(5);
        let asked = Asked {
            album: Some("l1".into()),
            ..Asked::default()
        };
        let answer = listed(&project, &asked).unwrap();
        assert_eq!(answer["total"], json!(2));
        assert_eq!(ids(&answer), [json!("p3"), json!("p1")]);
    }

    #[test]
    fn a_page_holds_a_hundred_rows_unless_asked_and_five_hundred_at_most() {
        let project = library(600);
        let all = listed(&project, &Asked::default()).unwrap();
        assert_eq!(ids(&all).len(), 100);
        assert_eq!(all["total"], json!(600));
        let asked = Asked {
            limit: Some(1000),
            ..Asked::default()
        };
        assert_eq!(ids(&listed(&project, &asked).unwrap()).len(), MOST);
    }

    #[test]
    fn an_album_that_is_not_there_is_refused() {
        let project = library(2);
        let asked = Asked {
            album: Some("l9".into()),
            ..Asked::default()
        };
        let refused = listed(&project, &asked).unwrap_err();
        assert_eq!(refused.data.unwrap()["reason"], "missing");
    }

    #[test]
    fn a_row_tells_the_file_the_size_as_shown_and_what_the_version_holds() {
        let mut project = library(1);
        let answer = listed(&project, &Asked::default()).unwrap();
        let row = &answer["photos"][0];
        assert_eq!(row["file"], "still.png");
        assert_eq!(row["media"], "m9");
        assert_eq!(
            (row["width"].clone(), row["height"].clone()),
            (json!(64), json!(48))
        );
        assert_eq!(row["versions"], json!(1));
        assert_eq!(row["layers"], json!(0));
        assert_eq!(row["edited"], false);
        assert_eq!(row["selection"], false);
        // Turned a quarter, the photo is shown as tall as it was wide, and it is edited.
        project.photos[0].current_mut().unwrap().frame.turns = 1;
        let answer = listed(&project, &Asked::default()).unwrap();
        let row = &answer["photos"][0];
        assert_eq!(
            (row["width"].clone(), row["height"].clone()),
            (json!(48), json!(64))
        );
        assert_eq!(row["edited"], true);
    }
}

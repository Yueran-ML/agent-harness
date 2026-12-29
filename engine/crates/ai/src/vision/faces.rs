//! The faces of media made into tracks, and the tracks of a project into its people (spec §13.2,
//! V2-06).
//!
//! - [`Tracker`]: the faces found in the samples of one media (two a second), each with its
//!   embedding and its [`quality`], linked from sample to sample by their overlap in two stages,
//!   as `ByteTrack` links its boxes: the surer faces first, then the less sure ones to the tracks
//!   left, so that a face that the detector is less sure of in one sample does not break its
//!   track, and begins none.
//! - [`track_of`]: a track as the face library keeps it, its embedding the mean of those of its
//!   [`BEST`] best faces.
//! - [`cluster`] and [`settle`]: the tracks of the whole project given to people. A track
//!   assigned by hand keeps its person; every other goes to the person whose centroid is nearest
//!   where it is near enough ([`SAME_PERSON`]); the rest are gathered into new people, unnamed.
//!   The centroids are then made again of the tracks.
//! - [`named_in`], [`replace`], [`carry_manual`]: what a media's `ai.people` holds, an analysis
//!   of a media put into the library, and what was assigned by hand kept through it.
//!
//! Nothing here runs a model or reads a picture: the server gives the faces, their embeddings and
//! their crops, and names the new people (the crate has no digest of its own). Boxes are in shares
//! of the upright picture (x right, y down, 0..1 over its width and its height): the overlap of
//! two boxes is the same in shares as in pixels.

#![allow(
    clippy::cast_precision_loss,
    clippy::cast_possible_truncation,
    clippy::similar_names,
    reason = "samples and frames are counted in whole numbers and measured in floats, far below \
              where a float loses one; a face and the faces, a track and the tracks are named \
              alike"
)]

use std::collections::{BTreeMap, BTreeSet};

use clavilux_model::people::{FaceCluster, FaceSample, FaceTrack, Faces, MediaFaces, Person};
use clavilux_model::Id;

use crate::cluster::{agglomerate, centroid, cosine};

/// The least score of a face that is matched in the first stage, and that may begin a track.
pub const HIGH: f32 = 0.6;

/// The least score of a face that is matched at all: one below [`HIGH`] only goes on a track.
pub const LOW: f32 = 0.4;

/// The least overlap (`IoU`) of a face with where a track is expected, or with its last box, for
/// the two to be matched.
pub const IOU: f32 = 0.3;

/// The most samples in a row that a track may miss and still go on.
pub const GAP: i64 = 2;

/// How many of a track's best faces its embedding is the mean of.
pub const BEST: usize = 5;

/// The least cosine of a track's embedding to a person's centroid for the track to be that
/// person's, and the cosine at which tracks are gathered into one new person: `OpenCV`'s
/// threshold of `SFace` for one person.
pub const SAME_PERSON: f32 = 0.363;

/// The side of the crop of a face whose sharpness is measured, in samples: `SFace`'s input.
pub const CROP: usize = 112;

/// The variance of the Laplacian of a crop whose sharpness counts a half: 100 on the 0..255 scale
/// that `OpenCV`'s measure of blur is read on, made one of luma of 0..1.
pub const SHARP_HALF: f32 = 100.0 / 65025.0;

/// The least overlap of a face of a track found again with the face of the same frame of a track
/// assigned by hand for the two to be one face ([`carry_manual`]).
pub const CARRIED_IOU: f32 = 0.5;

/// A face found in one sample of a media, ready to be tracked.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    /// The source frame of the sample.
    pub frame: i64,
    /// Its box: x, y, width and height, in shares of the upright picture.
    pub rect: [f32; 4],
    /// How sure the detector is of it, 0..1.
    pub score: f32,
    /// How good it is to know the person by ([`quality`]), 0..1: larger is better.
    pub quality: f32,
    /// Its embedding, L2-normalised.
    pub embedding: Vec<f32>,
}

/// How good a face is to know its person by, 0..1 (spec §13.2): its score times its sharpness
/// ([`sharpness`]) times how frontal it is ([`frontality`]), each held to 0..1.
#[must_use]
pub fn quality(score: f32, sharpness: f32, frontality: f32) -> f32 {
    held(score) * held(sharpness) * held(frontality)
}

/// How sharp the crop of a face is, 0..1 (spec §13.2): the variance `v` of the Laplacian of its
/// luma (`side` × `side` samples of 0..1, row after row; each inner sample against its four
/// neighbours), made `v / (v + SHARP_HALF)`. A crop smaller than 3 × 3, or of fewer samples than
/// its side says, is not sharp at all.
#[must_use]
pub fn sharpness(luma: &[f32], side: usize) -> f32 {
    if side < 3 || luma.len() < side * side {
        return 0.0;
    }
    let mut sum = 0.0_f64;
    let mut squares = 0.0_f64;
    for row in 1..side - 1 {
        for column in 1..side - 1 {
            let at = row * side + column;
            let laplacian =
                luma[at - 1] + luma[at + 1] + luma[at - side] + luma[at + side] - 4.0 * luma[at];
            let value = f64::from(laplacian);
            sum += value;
            squares += value * value;
        }
    }
    let count = ((side - 2) * (side - 2)) as f64;
    let mean = sum / count;
    let variance = (squares / count - mean * mean).max(0.0) as f32;
    if variance.is_nan() {
        return 0.0;
    }
    variance / (variance + SHARP_HALF)
}

/// How frontal a face is, 0..1 (spec §13.2): the distance between its eyes over the width of its
/// box, both in pixels: a face turned aside shows its eyes nearer together. A box of no width is
/// not frontal at all.
#[must_use]
pub fn frontality(right_eye: [f32; 2], left_eye: [f32; 2], width: f32) -> f32 {
    if width.is_nan() || width <= 0.0 {
        return 0.0;
    }
    held((left_eye[0] - right_eye[0]).hypot(left_eye[1] - right_eye[1]) / width)
}

/// `value` held to 0..1, a NaN made 0.
fn held(value: f32) -> f32 {
    if value.is_nan() {
        0.0
    } else {
        value.clamp(0.0, 1.0)
    }
}

/// The overlap of two boxes (x, y, width, height): the area that they share over the area of
/// both (`IoU`), 0 where they share none.
#[must_use]
pub fn iou(a: [f32; 4], b: [f32; 4]) -> f32 {
    let width = (a[0] + a[2]).min(b[0] + b[2]) - a[0].max(b[0]);
    let height = (a[1] + a[3]).min(b[1] + b[3]) - a[1].max(b[1]);
    if width <= 0.0 || height <= 0.0 {
        return 0.0;
    }
    let shared = width * height;
    let union = a[2] * a[3] + b[2] * b[3] - shared;
    if union > 0.0 {
        shared / union
    } else {
        0.0
    }
}

/// The middle of a box.
fn centre(rect: [f32; 4]) -> [f32; 2] {
    [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0]
}

/// A track as it is built: its number, the faces given to it, and the samples and boxes of its
/// last two faces, which tell where it is expected next.
#[derive(Clone, Debug)]
struct Building {
    number: u32,
    faces: Vec<Found>,
    /// The sample of its last face, and that face's box.
    last: (i64, [f32; 4]),
    /// The sample and the box of the face before the last, where it has one.
    before: Option<(i64, [f32; 4])>,
}

impl Building {
    /// The track numbered `number` that `face`, of sample `sample`, begins.
    fn begun(number: u32, sample: i64, face: Found) -> Building {
        Building {
            number,
            last: (sample, face.rect),
            before: None,
            faces: vec![face],
        }
    }

    /// `face`, of sample `sample`, added to it.
    fn take(&mut self, sample: i64, face: Found) {
        self.before = Some(self.last);
        self.last = (sample, face.rect);
        self.faces.push(face);
    }

    /// Whether a face of sample `sample` may still go on it: it missed at most [`GAP`] samples
    /// since its last face.
    fn is_open_at(&self, sample: i64) -> bool {
        sample > self.last.0 && sample - self.last.0 <= GAP + 1
    }

    /// Where its face is expected at `sample`: its last box, of its size, moved on at the pace
    /// at which it moved from the box before; the last box where it has only one face.
    fn expected(&self, sample: i64) -> [f32; 4] {
        let (at, rect) = self.last;
        let Some((was, before)) = self.before else {
            return rect;
        };
        let pace = (at - was).max(1) as f32;
        let ahead = (sample - at) as f32;
        let [x, y] = centre(rect);
        let [past_x, past_y] = centre(before);
        let moved = [
            x + (x - past_x) / pace * ahead,
            y + (y - past_y) / pace * ahead,
        ];
        [
            moved[0] - rect[2] / 2.0,
            moved[1] - rect[3] / 2.0,
            rect[2],
            rect[3],
        ]
    }

    /// How a face of box `rect` at `sample` fits it: its overlap with where it is expected, and
    /// with its last box.
    fn fit(&self, sample: i64, rect: [f32; 4]) -> (f32, f32) {
        (iou(self.expected(sample), rect), iou(self.last.1, rect))
    }
}

/// A face that may go on a track: how it fits it, and the places of both.
#[derive(Clone, Copy, Debug)]
struct Pair {
    expected: f32,
    last: f32,
    track: usize,
    face: usize,
}

/// The tracks of the faces of one media, built as its samples come, in order (spec §13.2).
///
/// The faces of a sample that score at least [`HIGH`] are matched first to the tracks that are
/// open, each to the track where it is expected most (its overlap with where the track is
/// expected, then with its last box; at least [`IOU`] with either), the best fits first; then
/// those that score at least [`LOW`] to the tracks left. A face of [`HIGH`] that no track takes
/// begins a track; one below it that none takes is let go, as is a face below [`LOW`]. A track
/// that missed more than [`GAP`] samples in a row takes no more faces.
#[derive(Clone, Debug, Default)]
pub struct Tracker {
    tracks: Vec<Building>,
}

impl Tracker {
    /// A tracker of no tracks yet.
    #[must_use]
    pub fn new() -> Tracker {
        Tracker::default()
    }

    /// The faces found in sample `sample` (the number of the sample within the media, each
    /// after the one before).
    pub fn push(&mut self, sample: i64, faces: Vec<Found>) {
        let (high, low): (Vec<Found>, Vec<Found>) = faces
            .into_iter()
            .filter(|face| face.score >= LOW)
            .partition(|face| face.score >= HIGH);
        let mut open: Vec<usize> = (0..self.tracks.len())
            .filter(|&index| self.tracks[index].is_open_at(sample))
            .collect();
        let unmatched = self.matched(sample, high, &mut open);
        self.matched(sample, low, &mut open);
        for face in unmatched {
            let number = u32::try_from(self.tracks.len()).unwrap_or(u32::MAX);
            self.tracks.push(Building::begun(number, sample, face));
        }
    }

    /// The faces of `faces` matched to the tracks whose places `open` holds, the best fits first:
    /// each face matched added to its track, whose place is taken out of `open`. The faces that
    /// no track took.
    fn matched(&mut self, sample: i64, faces: Vec<Found>, open: &mut Vec<usize>) -> Vec<Found> {
        let mut pairs = Vec::new();
        for (face, found) in faces.iter().enumerate() {
            for track in open.iter().copied() {
                let (expected, last) = self.tracks[track].fit(sample, found.rect);
                if expected.max(last) >= IOU {
                    let mut recent = self.tracks[track]
                        .faces
                        .iter()
                        .rev()
                        .filter(|prior| {
                            !prior.embedding.is_empty()
                                && prior.embedding.len() == found.embedding.len()
                        })
                        .take(3)
                        .peekable();
                    if recent.peek().is_some()
                        && recent.all(|prior| {
                            cosine(&prior.embedding, &found.embedding) < SAME_PERSON * 0.5
                        })
                    {
                        continue;
                    }
                    pairs.push(Pair {
                        expected,
                        last,
                        track,
                        face,
                    });
                }
            }
        }
        pairs.sort_by(|a, b| {
            b.expected
                .total_cmp(&a.expected)
                .then(b.last.total_cmp(&a.last))
                .then(a.track.cmp(&b.track))
                .then(a.face.cmp(&b.face))
        });
        let mut left: Vec<Option<Found>> = faces.into_iter().map(Some).collect();
        let mut taken = BTreeSet::new();
        for pair in pairs {
            if taken.contains(&pair.track) {
                continue;
            }
            if let Some(found) = left[pair.face].take() {
                self.tracks[pair.track].take(sample, found);
                taken.insert(pair.track);
            }
        }
        open.retain(|track| !taken.contains(track));
        left.into_iter().flatten().collect()
    }

    /// Every track built, in the order in which they began, as the library keeps it
    /// ([`track_of`]).
    #[must_use]
    pub fn finish(self) -> Vec<FaceTrack> {
        self.tracks
            .iter()
            .map(|track| track_of(track.number, &track.faces))
            .collect()
    }
}

/// The track numbered `number` of `faces` (in order of frame), as the library keeps it: its
/// samples; the best of them, the face of the highest quality (the first of equals), which the
/// page shows; and its embedding, the mean of those of its [`BEST`] best faces that have one,
/// L2-normalised (none where none has one). It is nobody's yet.
#[must_use]
pub fn track_of(number: u32, faces: &[Found]) -> FaceTrack {
    let mut order: Vec<usize> = (0..faces.len()).collect();
    order.sort_by(|&a, &b| {
        faces[b]
            .quality
            .total_cmp(&faces[a].quality)
            .then(a.cmp(&b))
    });
    let chosen: Vec<&[f32]> = order
        .iter()
        .map(|&index| faces[index].embedding.as_slice())
        .filter(|embedding| !embedding.is_empty())
        .take(BEST)
        .collect();
    FaceTrack {
        track: number,
        samples: faces
            .iter()
            .map(|face| FaceSample {
                frame: face.frame,
                rect: face.rect,
                score: face.score,
            })
            .collect(),
        best: order
            .first()
            .map_or(0, |&index| u32::try_from(index).unwrap_or(0)),
        embedding: if chosen.is_empty() {
            Vec::new()
        } else {
            centroid(&chosen)
        },
        person: None,
        manual: false,
    }
}

/// What names a new person: its id, made of its centroid and of a number of tries from 0, asked
/// again with the next number while the id it gave is taken.
pub type Namer<'a> = &'a dyn Fn(&[f32], u32) -> Id;

/// The people of a project's faces made again (spec §13.2): a track assigned by hand keeps its
/// person; every other track is given to the person of `people` whose centroid (of
/// `faces.people`) is nearest, where its cosine is at least [`SAME_PERSON`]; the rest are
/// agglomerated at [`SAME_PERSON`] into new people, unnamed, named by `name`, after the others
/// in the order of their first tracks. The centroids are then made again of the tracks, and the
/// people that are left without anything are let go ([`settle`]). The people as they then are.
pub fn cluster(faces: &mut Faces, people: &[Person], name: Namer<'_>) -> Vec<Person> {
    let known: Vec<(Id, Vec<f32>)> = faces
        .people
        .iter()
        .filter(|cluster| people.iter().any(|person| person.id == cluster.person))
        .map(|cluster| (cluster.person.clone(), cluster.centroid.clone()))
        .collect();
    let mut rest = Vec::new();
    for (media, entry) in faces.media.iter_mut().enumerate() {
        for (place, track) in entry.tracks.iter_mut().enumerate() {
            if track.manual {
                continue;
            }
            track.person = nearest(&known, &track.embedding);
            if track.person.is_none() && !track.embedding.is_empty() {
                rest.push((media, place));
            }
        }
    }
    let added = gathered(faces, &rest, people, name);
    let mut all = people.to_vec();
    all.extend(added);
    settle(faces, &all)
}

/// The person of `known` whose centroid is nearest to `embedding`, where its cosine is at least
/// [`SAME_PERSON`] (the first of equals); none of an embedding of nothing.
fn nearest(known: &[(Id, Vec<f32>)], embedding: &[f32]) -> Option<Id> {
    if embedding.is_empty() {
        return None;
    }
    let mut best: Option<(f32, &Id)> = None;
    for (person, middle) in known {
        let near = cosine(middle, embedding);
        if near >= SAME_PERSON && best.is_none_or(|(most, _)| near > most) {
            best = Some((near, person));
        }
    }
    best.map(|(_, person)| person.clone())
}

/// The tracks at the places `rest` of `faces` (media, track) agglomerated at [`SAME_PERSON`] into
/// new people, each of those tracks given its person: the new people, in the order of their
/// first tracks, each unnamed and named by `name` apart from the ids of `people` and of each
/// other.
fn gathered(
    faces: &mut Faces,
    rest: &[(usize, usize)],
    people: &[Person],
    name: Namer<'_>,
) -> Vec<Person> {
    if rest.is_empty() {
        return Vec::new();
    }
    let vectors: Vec<Vec<f32>> = rest
        .iter()
        .map(|&(media, place)| faces.media[media].tracks[place].embedding.clone())
        .collect();
    let numbers = agglomerate(&vectors, SAME_PERSON, None);
    let mut taken: BTreeSet<Id> = people.iter().map(|person| person.id.clone()).collect();
    let mut ids: BTreeMap<usize, Id> = BTreeMap::new();
    let mut added = Vec::new();
    for (index, &(media, place)) in rest.iter().enumerate() {
        let number = numbers.get(index).copied().unwrap_or(index);
        let id = if let Some(id) = ids.get(&number) {
            id.clone()
        } else {
            let members: Vec<&[f32]> = vectors
                .iter()
                .zip(&numbers)
                .filter(|(_, of)| **of == number)
                .map(|(vector, _)| vector.as_slice())
                .collect();
            let middle = if members.is_empty() {
                vectors[index].clone()
            } else {
                centroid(&members)
            };
            let id = fresh(&middle, &taken, name);
            taken.insert(id.clone());
            ids.insert(number, id.clone());
            added.push(Person {
                id: id.clone(),
                name: String::new(),
                role: String::new(),
            });
            id
        };
        faces.media[media].tracks[place].person = Some(id);
    }
    added
}

/// The id that `name` gives `centroid` at the first number of tries whose id is not `taken`.
fn fresh(centroid: &[f32], taken: &BTreeSet<Id>, name: Namer<'_>) -> Id {
    (0..u32::MAX)
        .map(|attempt| name(centroid, attempt))
        .find(|id| !taken.contains(id))
        .unwrap_or_else(|| name(centroid, u32::MAX))
}

/// The clusters of `faces` made again (spec §13.2), and the people of `people` that are kept, in
/// their order: a person is kept where a track is its, or where it has a name or a role. Its
/// cluster is the mean of the embeddings of its tracks; a person kept without a track keeps the
/// cluster it had, so that faces found later still come to it. A track whose person is not kept
/// is made nobody's (and stays assigned by hand where it was).
pub fn settle(faces: &mut Faces, people: &[Person]) -> Vec<Person> {
    let kept: Vec<Person> = people
        .iter()
        .filter(|person| {
            !person.name.is_empty() || !person.role.is_empty() || has_track(faces, &person.id)
        })
        .cloned()
        .collect();
    let ids: BTreeSet<&str> = kept.iter().map(|person| person.id.as_str()).collect();
    for entry in &mut faces.media {
        for track in &mut entry.tracks {
            if track
                .person
                .as_deref()
                .is_some_and(|person| !ids.contains(person))
            {
                track.person = None;
            }
        }
    }
    let clusters: Vec<FaceCluster> = kept
        .iter()
        .filter_map(|person| cluster_of(faces, &person.id))
        .collect();
    faces.people = clusters;
    kept
}

/// Whether a track of `faces` is `person`'s.
fn has_track(faces: &Faces, person: &str) -> bool {
    faces
        .media
        .iter()
        .flat_map(|entry| &entry.tracks)
        .any(|track| track.person.as_deref() == Some(person))
}

/// The cluster of `person`: the mean of the embeddings of its tracks; else the one that it had;
/// none where it had none.
fn cluster_of(faces: &Faces, person: &str) -> Option<FaceCluster> {
    let embeddings: Vec<&[f32]> = faces
        .media
        .iter()
        .flat_map(|entry| &entry.tracks)
        .filter(|track| track.person.as_deref() == Some(person) && !track.embedding.is_empty())
        .map(|track| track.embedding.as_slice())
        .collect();
    if embeddings.is_empty() {
        return faces
            .people
            .iter()
            .find(|cluster| cluster.person == person)
            .cloned();
    }
    Some(FaceCluster {
        person: person.to_owned(),
        centroid: centroid(&embeddings),
    })
}

/// The named people of `people` that a track of the media of identity digest `media` is of, in
/// the order of `people`, each once: what the `ai.people` of media of that file holds (spec §3.1:
/// named ones only).
#[must_use]
pub fn named_in(faces: &Faces, people: &[Person], media: &str) -> Vec<Id> {
    let Some(entry) = faces.media.iter().find(|entry| entry.media == media) else {
        return Vec::new();
    };
    let seen: BTreeSet<&str> = entry
        .tracks
        .iter()
        .filter_map(|track| track.person.as_deref())
        .collect();
    people
        .iter()
        .filter(|person| !person.name.is_empty() && seen.contains(person.id.as_str()))
        .map(|person| person.id.clone())
        .collect()
}

/// `entry` put into `faces` in the place of the entry of the same media, or after the others.
pub fn replace(faces: &mut Faces, entry: MediaFaces) {
    if let Some(old) = faces.media.iter_mut().find(|old| old.media == entry.media) {
        *old = entry;
    } else {
        faces.media.push(entry);
    }
}

/// The tracks of `made`, the faces of media found again, given the person of the track of `old`
/// (its tracks before) assigned by hand that holds the most of their samples (one of the same
/// frame whose box overlaps by at least [`CARRIED_IOU`]), where it holds at least half of them,
/// and marked as assigned by hand: so that what was assigned by hand outlives an analysis made
/// again (the first of equals).
pub fn carry_manual(old: &MediaFaces, made: &mut MediaFaces) {
    for track in &mut made.tracks {
        let mut best: Option<(usize, &FaceTrack)> = None;
        for by_hand in old.tracks.iter().filter(|other| other.manual) {
            let shared = shared_samples(by_hand, track);
            if shared > 0
                && shared * 2 >= track.samples.len()
                && best.is_none_or(|(most, _)| shared > most)
            {
                best = Some((shared, by_hand));
            }
        }
        if let Some((_, by_hand)) = best {
            track.person.clone_from(&by_hand.person);
            track.manual = true;
        }
    }
}

/// How many samples of `track` `other` holds too: of the same frame, their boxes overlapping by
/// at least [`CARRIED_IOU`].
fn shared_samples(other: &FaceTrack, track: &FaceTrack) -> usize {
    track
        .samples
        .iter()
        .filter(|sample| {
            other
                .samples
                .binary_search_by_key(&sample.frame, |theirs| theirs.frame)
                .is_ok_and(|at| iou(other.samples[at].rect, sample.rect) >= CARRIED_IOU)
        })
        .count()
}

#[cfg(test)]
#[path = "faces_tests.rs"]
mod tests;

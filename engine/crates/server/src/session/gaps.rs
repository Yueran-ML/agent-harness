//! What `media.import` tells of the sequences of `CinemaDNG` that it takes in with frames
//! missing: each such media, how many of its frames are missing, and the first runs of them
//! (`gaps` of its answer). A gap is drawn as the frame before it; the user is told of it here, as
//! the media is taken in, and in the media's details (`said.metadata` of `raw.get`).
//!
//! Nothing of it is kept in the project: it is found again from the folder of the frames.

use std::path::Path;

use columbina_media::cinema_dng::{self, Sequence};
use columbina_model::Media;
use serde::Serialize;

/// A sequence taken in with frames missing, as `media.import` tells it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub(super) struct Gaps {
    /// The media, by its id.
    pub media: String,
    /// Its name, as the pool shows it (`A001_[000001-000240].dng`).
    pub name: String,
    /// How many of its frames are missing.
    pub missing: u64,
    /// The first [`cinema_dng::TOLD_RANGES`] runs of them, each from the number of its first
    /// file to that of its last.
    pub ranges: Vec<[u64; 2]>,
}

/// The gaps of a sequence, of media of the name `name`, told of the media whose id is not known
/// yet; none of one that has none.
fn gaps_of(sequence: &Sequence, name: &str) -> Option<Gaps> {
    if sequence.missing.is_empty() {
        return None;
    }
    Some(Gaps {
        media: String::new(),
        name: name.to_owned(),
        missing: u64::try_from(sequence.missing.len()).unwrap_or(u64::MAX),
        ranges: sequence
            .gaps()
            .into_iter()
            .take(cinema_dng::TOLD_RANGES)
            .map(|(first, last)| [first, last])
            .collect(),
    })
}

/// Whether media is a sequence of `CinemaDNG`, by the codec of its picture.
fn is_sequence(media: &Media) -> bool {
    media
        .facts
        .video
        .as_ref()
        .is_some_and(|video| video.codec == cinema_dng::CODEC)
}

/// Whether any of media is a sequence of `CinemaDNG`, whose gaps are to be found.
pub(super) fn any_sequence(media: &[Media]) -> bool {
    media.iter().any(is_sequence)
}

/// Of media read to be taken in, in their order, the place of each that is a sequence of
/// `CinemaDNG` with frames missing, and its gaps (without its id). The folder of each is listed
/// again; one that cannot be is told nothing of. This blocks.
pub(super) fn found(media: &[Media]) -> Vec<(usize, Gaps)> {
    media
        .iter()
        .enumerate()
        .filter(|(_, media)| is_sequence(media))
        .filter_map(|(at, media)| {
            let sequence = Sequence::of_path(Path::new(&media.path)).ok()??;
            Some((at, gaps_of(&sequence, &media.name)?))
        })
        .collect()
}

/// The gaps found, each told of the media whose id is in `added` at its place: the ids of the
/// media taken in, in the order that they were read.
pub(super) fn told(found: Vec<(usize, Gaps)>, added: &[String]) -> Vec<Gaps> {
    found
        .into_iter()
        .filter_map(|(at, mut gaps)| {
            gaps.media.clone_from(added.get(at)?);
            Some(gaps)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    /// A sequence of `clip_` frames numbered from 1 to 12, of which `missing` are missing.
    fn sequence(missing: Vec<u64>) -> Sequence {
        Sequence {
            folder: PathBuf::from("C:/clips/A001"),
            prefix: "clip_".to_owned(),
            suffix: ".dng".to_owned(),
            digits: 6,
            first: 1,
            last: 12,
            missing,
            bytes: 0,
        }
    }

    #[test]
    fn a_sequence_with_frames_missing_is_told_by_its_count_and_its_first_runs() {
        let gaps = gaps_of(
            &sequence(vec![3, 4, 6, 8, 9, 10]),
            "clip_[000001-000012].dng",
        )
        .unwrap();
        assert_eq!(gaps.missing, 6);
        assert_eq!(gaps.ranges, [[3, 4], [6, 6], [8, 10]]);
        assert_eq!(gaps.name, "clip_[000001-000012].dng");
        assert_eq!(gaps_of(&sequence(Vec::new()), "whole"), None);
        let told = told(vec![(1, gaps)], &["m3".to_owned(), "m4".to_owned()]);
        assert_eq!(
            told.iter()
                .map(|gaps| gaps.media.as_str())
                .collect::<Vec<_>>(),
            ["m4"]
        );
        assert_eq!(
            serde_json::to_value(&told[0]).unwrap(),
            serde_json::json!({
                "media": "m4",
                "name": "clip_[000001-000012].dng",
                "missing": 6,
                "ranges": [[3, 4], [6, 6], [8, 10]],
            })
        );
    }

    #[test]
    fn only_the_first_runs_of_many_gaps_are_told() {
        let missing: Vec<u64> = (2..=11).step_by(2).collect();
        let gaps = gaps_of(&sequence(missing), "clip").unwrap();
        assert_eq!(gaps.missing, 5);
        assert_eq!(gaps.ranges.len(), cinema_dng::TOLD_RANGES);
        let mut many: Vec<u64> = (2..=11).step_by(2).collect();
        many.push(12);
        let mut wide = sequence(many);
        wide.last = 14;
        let gaps = gaps_of(&wide, "clip").unwrap();
        assert_eq!(gaps.missing, 6);
        assert_eq!(gaps.ranges.len(), cinema_dng::TOLD_RANGES);
        assert_eq!(gaps.ranges[0], [2, 2]);
    }
}

//! Which recordings are of one camera, to share an angle of a multicam clip: a camera that was
//! stopped and started through an event leaves several files, which lie one after another on
//! one track (`DaVinci Resolve`: "Detect clips from same camera", Reference Manual of Resolve
//! 20, p. 891).
//!
//! A recording is known by the first of these that it has, each of which may be switched off:
//!
//! 1. the name of its reel ([`Rule::Reel`]): recordings of one reel are of one camera;
//! 2. its camera, as the user wrote it ([`Rule::Camera`]);
//! 3. where it lies and what it is ([`Rule::Folder`]): recordings in one folder, of one codec,
//!    one size and one rate of frames, are of one camera, unless two of them ran at the same
//!    time, which one camera cannot. This rule is ours: `DaVinci Resolve` knows a camera by
//!    what is written of it alone.
//!
//! Two recordings share an angle where they are known by the same rule and it says the same
//! of both. So a recording with the name of a reel and one without are not of one angle by the
//! folder that they share: the reel is what is known of the first, and the second has none.
//! A recording that has none of them, with every rule that it has switched off, is an angle of
//! its own.

use std::collections::HashMap;

use columbina_model::{Rate, Time};
use serde::{Deserialize, Serialize};

use crate::clock::flicks_of;

/// What is known of a recording that says which camera it is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Described<'a> {
    /// The name of its reel, where its file says one.
    pub reel: Option<&'a str>,
    /// Its camera, where the user wrote one.
    pub camera: Option<&'a str>,
    /// The folder that its file lies in, written as the folders of two files are to be
    /// compared (on a system that tells no cases apart, in one case).
    pub folder: &'a str,
    /// The codec of its picture, or of its sound where it has no picture.
    pub codec: &'a str,
    /// The width of its picture, 0 where it has none.
    pub width: u32,
    /// The height of its picture, 0 where it has none.
    pub height: u32,
    /// The rate of its picture, where it has one.
    pub rate: Option<Rate>,
    /// When it started and when it ended, on one clock for all the recordings, where that
    /// is known: from its timecode and how long it lasts.
    pub span: Option<(Time, Time)>,
}

/// Which of the rules are used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Rules {
    /// By the name of the reel.
    pub reel: bool,
    /// By the camera that the user wrote.
    pub camera: bool,
    /// By the folder, the codec, the size and the rate.
    pub folder: bool,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            reel: true,
            camera: true,
            folder: true,
        }
    }
}

impl Rules {
    /// None of them: every recording is an angle of its own.
    pub const NONE: Rules = Rules {
        reel: false,
        camera: false,
        folder: false,
    };
}

/// What recordings were found to be of one camera by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    /// The name of their reel.
    Reel,
    /// The camera that the user wrote.
    Camera,
    /// Their folder, their codec, their size and their rate.
    Folder,
}

/// The recordings of one camera.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Angle {
    /// What they are known by; none of a recording that is known by nothing.
    pub by: Option<Rule>,
    /// Their places in the list: those whose times are known in the order of their starts,
    /// then the others as they were listed.
    pub recordings: Vec<usize>,
}

/// What a recording is known by.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum Known {
    Reel(String),
    Camera(String),
    Folder {
        folder: String,
        codec: String,
        size: (u32, u32),
        rate: Option<Rate>,
    },
}

impl Known {
    fn rule(&self) -> Rule {
        match self {
            Known::Reel(_) => Rule::Reel,
            Known::Camera(_) => Rule::Camera,
            Known::Folder { .. } => Rule::Folder,
        }
    }
}

/// A name as two of them are compared: without the blanks about it, in small letters; none
/// of one that is empty.
fn name_of(name: Option<&str>) -> Option<String> {
    let name = name?.trim();
    (!name.is_empty()).then(|| name.to_lowercase())
}

/// What `one` is known by under `rules`.
fn known(one: &Described, rules: Rules) -> Option<Known> {
    if let Some(reel) = name_of(one.reel).filter(|_| rules.reel) {
        return Some(Known::Reel(reel));
    }
    if let Some(camera) = name_of(one.camera).filter(|_| rules.camera) {
        return Some(Known::Camera(camera));
    }
    rules.folder.then(|| Known::Folder {
        folder: one.folder.to_owned(),
        codec: one.codec.to_owned(),
        size: (one.width, one.height),
        rate: one.rate,
    })
}

/// Whether two recordings ran at the same time, where the times of both are known.
fn together(one: &Described, other: &Described) -> bool {
    let (Some((from, to)), Some((theirs_from, theirs_to))) = (one.span, other.span) else {
        return false;
    };
    flicks_of(from) < flicks_of(theirs_to) && flicks_of(theirs_from) < flicks_of(to)
}

/// The recordings of `media` gathered into angles, one for each camera, under `rules` (see
/// the module's doc). The angles are in the order of the first recording of each in the list.
#[must_use]
pub fn same_camera(media: &[Described], rules: Rules) -> Vec<Angle> {
    let mut angles: Vec<Angle> = Vec::new();
    // The angles of each thing that recordings are known by: more than one of a folder whose
    // recordings ran at the same time.
    let mut of: HashMap<Known, Vec<usize>> = HashMap::new();
    for (index, one) in media.iter().enumerate() {
        let Some(key) = known(one, rules) else {
            angles.push(Angle {
                by: None,
                recordings: vec![index],
            });
            continue;
        };
        let rule = key.rule();
        let theirs = of.entry(key).or_default();
        let joined = theirs.iter().copied().find(|&angle| {
            rule != Rule::Folder
                || !angles[angle]
                    .recordings
                    .iter()
                    .any(|&other| together(one, &media[other]))
        });
        if let Some(angle) = joined {
            angles[angle].recordings.push(index);
        } else {
            theirs.push(angles.len());
            angles.push(Angle {
                by: Some(rule),
                recordings: vec![index],
            });
        }
    }
    for angle in &mut angles {
        // Stable: those of no known time stay as they were listed, after the others.
        angle.recordings.sort_by_key(|&index| {
            media[index]
                .span
                .map_or(i64::MAX, |(from, _)| flicks_of(from))
        });
    }
    angles
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: Described = Described {
        reel: None,
        camera: None,
        folder: "D:/shoot/cam",
        codec: "h264",
        width: 1920,
        height: 1080,
        rate: Some(Rate { num: 25, den: 1 }),
        span: None,
    };

    /// A span of seconds on the clock.
    #[allow(
        clippy::unnecessary_wraps,
        reason = "a span as a recording describes one, which may have none"
    )]
    fn span(from: i64, to: i64) -> Option<(Time, Time)> {
        let time = |ticks: i64| Time { ticks, scale: 1 };
        Some((time(from), time(to)))
    }

    fn members(angles: &[Angle]) -> Vec<Vec<usize>> {
        angles
            .iter()
            .map(|angle| angle.recordings.clone())
            .collect()
    }

    #[test]
    fn recordings_of_one_reel_share_an_angle_wherever_they_lie() {
        let media = [
            Described {
                reel: Some("A001"),
                ..PLAIN
            },
            Described {
                reel: Some("B001"),
                ..PLAIN
            },
            Described {
                reel: Some(" a001 "),
                folder: "E:/other",
                codec: "hevc",
                ..PLAIN
            },
        ];
        let angles = same_camera(&media, Rules::default());
        assert_eq!(members(&angles), [vec![0, 2], vec![1]]);
        assert!(angles.iter().all(|angle| angle.by == Some(Rule::Reel)));
    }

    #[test]
    fn a_recording_is_known_by_the_first_of_the_rules_that_it_has() {
        let media = [
            // A reel and a camera: known by the reel.
            Described {
                reel: Some("A001"),
                camera: Some("B"),
                ..PLAIN
            },
            // A camera alone.
            Described {
                camera: Some("B"),
                ..PLAIN
            },
            Described {
                camera: Some("b"),
                folder: "E:/card2",
                ..PLAIN
            },
            // Neither: known by its folder, as the next is.
            PLAIN,
            PLAIN,
            // An empty name is none.
            Described {
                reel: Some("  "),
                camera: Some(""),
                ..PLAIN
            },
        ];
        let angles = same_camera(&media, Rules::default());
        assert_eq!(members(&angles), [vec![0], vec![1, 2], vec![3, 4, 5]]);
        assert_eq!(
            angles.iter().map(|angle| angle.by).collect::<Vec<_>>(),
            [Some(Rule::Reel), Some(Rule::Camera), Some(Rule::Folder)]
        );
    }

    #[test]
    fn recordings_of_one_folder_and_one_kind_share_an_angle_unless_they_ran_together() {
        let media = [
            Described {
                span: span(100, 200),
                ..PLAIN
            },
            // Ran while the first did: another camera, into the same folder.
            Described {
                span: span(150, 400),
                ..PLAIN
            },
            // After the first, and while the second ran: of the camera of the first.
            Described {
                span: span(200, 300),
                ..PLAIN
            },
            // Another size, another rate, another codec, another folder: each another camera.
            Described {
                width: 3840,
                height: 2160,
                span: span(500, 600),
                ..PLAIN
            },
            Described {
                rate: Some(Rate {
                    num: 30000,
                    den: 1001,
                }),
                span: span(500, 600),
                ..PLAIN
            },
            Described {
                codec: "hevc",
                span: span(500, 600),
                ..PLAIN
            },
            Described {
                folder: "D:/shoot/cam2",
                span: span(500, 600),
                ..PLAIN
            },
            // After all of them: of the first camera that it did not run with.
            Described {
                span: span(700, 800),
                ..PLAIN
            },
            // Of no known time: nothing says that it ran with another.
            PLAIN,
        ];
        let angles = same_camera(&media, Rules::default());
        assert_eq!(
            members(&angles),
            [
                vec![0, 2, 7, 8],
                vec![1],
                vec![3],
                vec![4],
                vec![5],
                vec![6]
            ]
        );
    }

    #[test]
    fn each_rule_may_be_switched_off() {
        let media = [
            Described {
                reel: Some("A001"),
                camera: Some("B"),
                ..PLAIN
            },
            Described {
                reel: Some("A002"),
                camera: Some("B"),
                ..PLAIN
            },
            PLAIN,
        ];
        let by = |rules: Rules| members(&same_camera(&media, rules));
        assert_eq!(by(Rules::default()), [vec![0], vec![1], vec![2]]);
        // Without the reels, which here name each clip, the camera joins the first two.
        let no_reel = Rules {
            reel: false,
            ..Rules::default()
        };
        assert_eq!(by(no_reel), [vec![0, 1], vec![2]]);
        // With the folder alone, all three are of one.
        let folder = Rules {
            folder: true,
            ..Rules::NONE
        };
        assert_eq!(by(folder), [vec![0, 1, 2]]);
        // With none, each is an angle of its own, known by nothing.
        let alone = same_camera(&media, Rules::NONE);
        assert_eq!(members(&alone), [vec![0], vec![1], vec![2]]);
        assert!(alone.iter().all(|angle| angle.by.is_none()));
        // Without the folder, a recording that has neither name is alone.
        let names = Rules {
            folder: false,
            ..Rules::default()
        };
        let angles = same_camera(&media, names);
        assert_eq!(angles[2].by, None);
    }

    #[test]
    fn the_recordings_of_an_angle_are_in_the_order_of_their_starts() {
        let media = [
            Described {
                camera: Some("A"),
                span: span(900, 950),
                ..PLAIN
            },
            Described {
                camera: Some("A"),
                ..PLAIN
            },
            Described {
                camera: Some("A"),
                span: span(100, 150),
                ..PLAIN
            },
            // By what is written they are of one camera even where they ran together.
            Described {
                camera: Some("A"),
                span: span(120, 300),
                ..PLAIN
            },
        ];
        let angles = same_camera(&media, Rules::default());
        assert_eq!(members(&angles), [vec![2, 3, 0, 1]]);
        assert_eq!(same_camera(&[], Rules::default()), [] as [Angle; 0]);
    }
}

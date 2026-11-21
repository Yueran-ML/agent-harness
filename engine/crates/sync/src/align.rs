//! What aligning two recordings gives, by whatever it was done: where the second lies against
//! the first, and how surely.

use columbina_model::{Rate, Time};
use serde::{Deserialize, Serialize};

use crate::coarse::{Coarse, ACCEPTED, REJECTED};
use crate::fine::Fine;
use crate::line::FEWEST_FOR_A_SLOPE;
use crate::SyncError;

/// What two recordings were aligned by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Method {
    /// The sound that both heard.
    Sound,
    /// Where each says that it lies on the clock.
    Timecode,
    /// The In point set on each.
    In,
    /// The Out point set on each.
    Out,
}

/// Why a recording could not be laid against another, or on the timeline of the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reason {
    /// Nothing of it was found in the other: they share no sound, or too little.
    NoOverlap,
    /// A lag stood out, but not far enough to be taken.
    LowConfidence,
    /// It is silent.
    Silent,
}

/// The drift of the clock of the second recording against that of the first, as the windows
/// measured it. It is told, and nothing is put right by it.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Drift {
    /// The drift in parts in a million: above 0 where the second recording, played at the rate
    /// that it says, runs ahead of the first.
    pub ppm: f64,
    /// How far apart the two are at the end of what they share, where they are together at its
    /// start, in seconds: above 0 where the second has run ahead.
    pub apart: f64,
    /// How long they run together, in seconds.
    pub over: f64,
    /// How many windows the drift was fitted to.
    pub windows: usize,
    /// How many windows were to be measured.
    pub of: usize,
    /// The root of the mean square of what those windows lie from the line, in seconds.
    pub rms: f64,
}

impl Drift {
    /// How many frames of `rate` apart the two are at the end of what they share: above 0
    /// where the second has run ahead.
    #[must_use]
    pub fn frames_apart(&self, rate: Rate) -> f64 {
        self.apart * f64::from(rate.num) / f64::from(rate.den.max(1))
    }

    /// Whether the two are more than half a frame of `rate` apart at the end: from there a
    /// cut between them is seen to be out of step.
    #[must_use]
    pub fn warns(&self, rate: Rate) -> bool {
        self.frames_apart(rate).abs() > 0.5
    }
}

/// What the sound told of an alignment.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sound {
    /// The best score of the features over the next best ([`Coarse::ratio`]).
    pub ratio: f64,
    /// The correlation of the features over what overlaps ([`Coarse::strength`]).
    pub strength: f64,
    /// Whether windows of the sound itself measured the lag to the sample; where not, it is
    /// that of the features, to the hundredth of a second.
    pub refined: bool,
    /// What of the lag was rounded away to a whole sample, in samples: from −0.5 to 0.5.
    pub rest: f64,
    /// How long the two run together, in seconds.
    pub over: f64,
    /// The drift, where at least three windows measured it.
    pub drift: Option<Drift>,
}

/// Where the second of two recordings lies against the first.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Alignment {
    /// What they were aligned by.
    pub method: Method,
    /// Where the start of the second lies after the start of the first: below 0 where the
    /// second starts first. By sound it is a whole number of samples, its scale their rate,
    /// and it is the lag where the two first run together, which the drift then changes; by
    /// the others it counts [`crate::FLICKS`].
    pub lag: Time,
    /// How surely, from 0 to 1: by sound as [`Coarse::confidence`]; 1 by the others, which
    /// are as right as the timecode or the points are.
    pub confidence: f64,
    /// What the sound told, by sound.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<Sound>,
}

/// What came of aligning two recordings.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Where the second lies against the first.
    Aligned(Alignment),
    /// Why it is not known.
    Failed(Reason),
}

/// What the features found, judged: the lag where its confidence is [`ACCEPTED`], and else why
/// the two are not laid against each other. Below [`REJECTED`] nothing stood out, and nothing
/// was found; features that are not alike are told as nothing found too.
///
/// # Errors
/// The [`Reason`] why there is no lag to take.
pub fn judged(found: Result<Coarse, SyncError>) -> Result<Coarse, Reason> {
    match found {
        Ok(coarse) if coarse.confidence >= ACCEPTED => Ok(coarse),
        Ok(coarse) if coarse.confidence >= REJECTED => Err(Reason::LowConfidence),
        Err(SyncError::Silent) => Err(Reason::Silent),
        Ok(_) | Err(_) => Err(Reason::NoOverlap),
    }
}

/// The alignment by sound of two recordings of `first_len` and `second_len` samples at `rate`
/// a second, from what their features found and, where windows of the sound measured it, what
/// those found.
///
/// The lag is the one where the two first run together: at the start of the second where it
/// starts within the first, else at the start of the first.
#[must_use]
pub fn by_sound(
    rate: u32,
    first_len: u64,
    second_len: u64,
    coarse: &Coarse,
    fine: Option<&Fine>,
) -> Alignment {
    let track = fine.map_or_else(|| coarse.in_samples(rate), |fine| fine.track);
    let per_second = f64::from(rate.max(1));
    // On the first recording: where the second starts, and where the first of them ends.
    let from = track.place_of(0.0).max(0.0);
    let to = track
        .place_of(second_len as f64)
        .min(first_len as f64)
        .max(from);
    let lag = track.lag_at(from);
    let whole = lag.round();
    let over = (to - from) / per_second;
    let drift = fine
        .filter(|fine| fine.used >= FEWEST_FOR_A_SLOPE)
        .map(|fine| Drift {
            ppm: track.ppm(),
            apart: (track.lag_at(to) - lag) / per_second,
            over,
            windows: fine.used,
            of: fine.of,
            rms: fine.rms / per_second,
        });
    Alignment {
        method: Method::Sound,
        lag: Time {
            ticks: whole as i64,
            scale: rate,
        },
        confidence: coarse.confidence,
        sound: Some(Sound {
            ratio: coarse.ratio,
            strength: coarse.strength,
            refined: fine.is_some(),
            rest: lag - whole,
            over,
            drift,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::line::Track;

    fn coarse(lag: f64, confidence: f64) -> Coarse {
        Coarse {
            track: Track {
                at: 3000.0,
                lag,
                slope: 0.0,
            },
            confidence,
            ratio: 1.0 + confidence,
            strength: 0.6,
            overlap: 2000,
            blocks: 1,
            of: 1,
        }
    }

    #[test]
    fn a_lag_is_taken_from_a_confidence_of_a_half_and_nothing_was_found_below_a_fifth() {
        assert_eq!(judged(Ok(coarse(5.0, 0.5))), Ok(coarse(5.0, 0.5)));
        assert_eq!(judged(Ok(coarse(5.0, 0.49))), Err(Reason::LowConfidence));
        assert_eq!(judged(Ok(coarse(5.0, 0.2))), Err(Reason::LowConfidence));
        assert_eq!(judged(Ok(coarse(5.0, 0.19))), Err(Reason::NoOverlap));
        assert_eq!(judged(Err(SyncError::Silent)), Err(Reason::Silent));
        for nothing in [
            SyncError::NoOverlap,
            SyncError::TooShort,
            SyncError::Mismatch,
            SyncError::Rate(22050),
        ] {
            assert_eq!(judged(Err(nothing)), Err(Reason::NoOverlap));
        }
    }

    #[test]
    fn without_windows_the_lag_of_the_features_is_given_in_samples() {
        // 1234.4 features of 80 samples: 98752 samples.
        let aligned = by_sound(8000, 480_000, 160_000, &coarse(1234.4, 0.9), None);
        assert_eq!(aligned.method, Method::Sound);
        assert_eq!(
            aligned.lag,
            Time {
                ticks: 98_752,
                scale: 8000
            }
        );
        let sound = aligned.sound.unwrap();
        assert!(!sound.refined && sound.drift.is_none());
        assert!((sound.over - 20.0).abs() < 1e-9);
        assert!(sound.rest.abs() < 1e-6);
        assert!((aligned.confidence - 0.9).abs() < 1e-12);
    }

    #[test]
    fn the_lag_is_the_one_where_the_two_first_run_together_and_the_drift_is_told_from_there() {
        // The second starts 2 s before the first and drifts 50 parts in a million against it:
        // measured at 10 s of the first, the lag is −16000 samples there.
        let fine = Fine {
            track: Track {
                at: 80_000.0,
                lag: -16_000.0,
                slope: 50e-6,
            },
            used: 12,
            of: 14,
            rms: 0.2,
            strength: 0.7,
        };
        let aligned = by_sound(8000, 800_000, 2_000_000, &coarse(-200.0, 1.0), Some(&fine));
        // At the start of the first, 80000 samples earlier, the lag is 4 samples less.
        assert_eq!(aligned.lag.ticks, -16_004);
        let sound = aligned.sound.unwrap();
        assert!(sound.refined);
        let drift = sound.drift.unwrap();
        assert!((drift.ppm - 50.0).abs() < 1e-9);
        // They run together for the 100 s of the first, and are 5 ms apart at its end.
        assert!((drift.over - 100.0).abs() < 1e-9);
        assert!((drift.apart - 0.005).abs() < 1e-9);
        assert_eq!((drift.windows, drift.of), (12, 14));
        let film = Rate { num: 24, den: 1 };
        assert!((drift.frames_apart(film) - 0.12).abs() < 1e-9);
        assert!(!drift.warns(film));
        // At 120 frames a second that is more than half a frame.
        assert!(drift.warns(Rate { num: 120, den: 1 }));
    }

    #[test]
    fn fewer_windows_than_three_measure_a_lag_and_no_drift() {
        let fine = Fine {
            track: Track::steady(4013.2),
            used: 2,
            of: 9,
            rms: 0.1,
            strength: 0.4,
        };
        let aligned = by_sound(8000, 800_000, 80_000, &coarse(50.0, 0.8), Some(&fine));
        assert_eq!(aligned.lag.ticks, 4013);
        let sound = aligned.sound.unwrap();
        assert!(sound.refined && sound.drift.is_none());
        assert!((sound.rest - 0.2).abs() < 1e-9);
        assert!((sound.over - 10.0).abs() < 1e-9);
    }

    #[test]
    fn an_alignment_is_written_without_what_the_sound_told_where_it_was_not_by_sound() {
        let by_timecode = Alignment {
            method: Method::Timecode,
            lag: Time {
                ticks: 705_600_000,
                scale: 705_600_000,
            },
            confidence: 1.0,
            sound: None,
        };
        let written = serde_json::to_value(Outcome::Aligned(by_timecode)).unwrap();
        assert_eq!(
            written,
            serde_json::json!({"aligned": {
                "method": "timecode",
                "lag": {"ticks": 705_600_000, "scale": 705_600_000},
                "confidence": 1.0,
            }})
        );
        let read: Outcome = serde_json::from_value(written).unwrap();
        assert_eq!(read, Outcome::Aligned(by_timecode));
        assert_eq!(
            serde_json::to_value(Outcome::Failed(Reason::LowConfidence)).unwrap(),
            serde_json::json!({"failed": "low_confidence"})
        );
    }
}

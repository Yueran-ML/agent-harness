//! Timecode: the number that a frame is known by to an editor, `HH:MM:SS:FF`, as a timeline
//! counts its frames from the timecode of its first, and as a file of a camera says where its
//! first frame lies on the clock of the day or of its tape.
//!
//! A [`Timecode`] is the number of a frame, counted from `00:00:00:00` at the rate of what it
//! is of, and whether it is written dropping frames. The number is all that is counted with:
//! frame `k` of a timeline that starts at number `n` is number `n + k`, whichever way it is
//! written. How it is written is for the eye, and for the files of other editors, which carry
//! it as text.
//!
//! # Seconds of timecode
//!
//! A second of timecode has a whole number of frames, the rate rounded to the nearest whole
//! ([`Timecode::nominal`]): 30 at 29.97, 24 at 23.976, 60 at 59.94. So at such a rate the
//! timecode runs slow against the clock: an hour of it lasts 3.6 s longer than an hour.
//!
//! # Dropping frames
//!
//! Drop-frame timecode keeps up with the clock at 29.97 frames a second by passing over two
//! numbers, `;00` and `;01`, at the start of every minute but each tenth (SMPTE ST 12-1); no
//! frame is dropped, only numbers. At 59.94 it passes over four, and at any whole multiple
//! `k` of 30000/1001 over `2k`. It is written with a `;` before its frames, `01:00:00;00`.
//! No other rate counts so ([`Timecode::drops_at`]): 23.976 has no drop-frame timecode, and a
//! whole rate needs none.
//!
//! A day of timecode is 24 hours of it ([`Timecode::frames_a_day`]): the number of a frame is
//! from 0 up to that, and the timecode of a frame past the end of the day is written from
//! `00:00:00:00` again.

use serde::{Deserialize, Serialize};

use crate::ops::OpError;
use crate::time::Rate;

/// The number of a frame from `00:00:00:00`, and whether it is written dropping frames.
///
/// It is written `{"frame": 90000, "drop_frame": false}`; `drop_frame` may be left out, as not.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Timecode {
    /// The number of the frame: how many frames after `00:00:00:00` it is, at the rate of the
    /// timeline or of the media that it is of.
    pub frame: i64,
    /// Whether it is written dropping frames, with a `;` before its frames. Only at a rate that
    /// is a whole multiple of 30000/1001.
    #[serde(default)]
    pub drop_frame: bool,
}

impl Timecode {
    /// `00:00:00:00`, not dropping frames: where a timeline starts that says nothing else.
    pub const ZERO: Timecode = Timecode {
        frame: 0,
        drop_frame: false,
    };

    /// Whether it is [`Timecode::ZERO`], which a timeline does not write.
    #[must_use]
    pub fn is_zero(&self) -> bool {
        *self == Self::ZERO
    }

    /// The whole number of frames that a second of timecode has at `rate`: the rate rounded to
    /// the nearest whole number, and at least 1. 30 at 29.97, 24 at 23.976.
    #[must_use]
    pub fn nominal(rate: Rate) -> i64 {
        let (num, den) = (i64::from(rate.num), i64::from(rate.den.max(1)));
        ((num + den / 2) / den).max(1)
    }

    /// Whether timecode may drop frames at `rate`: a whole multiple of 30000/1001, as 29.97,
    /// 59.94 and 119.88 are.
    #[must_use]
    pub fn drops_at(rate: Rate) -> bool {
        let (num, den) = (u64::from(rate.num), u64::from(rate.den));
        den != 0 && num != 0 && (num * 1001).is_multiple_of(den * 30000)
    }

    /// How many numbers drop-frame timecode passes over at the start of a minute at `rate`: 2
    /// for each 30 frames of a second of timecode.
    fn dropped(rate: Rate) -> i64 {
        2 * (Self::nominal(rate) / 30)
    }

    /// How many frames 24 hours of timecode have at `rate`, dropping frames or not.
    #[must_use]
    pub fn frames_a_day(rate: Rate, drop_frame: bool) -> i64 {
        let whole = Self::nominal(rate) * 86400;
        if drop_frame {
            // Of the 1440 minutes of a day, all but each tenth pass over their first numbers.
            whole - Self::dropped(rate) * (1440 - 144)
        } else {
            whole
        }
    }

    /// `01:00:00:00` at `rate`, not dropping frames: where a new timeline starts, as one of
    /// `DaVinci Resolve` does.
    #[must_use]
    pub fn hour(rate: Rate) -> Timecode {
        Timecode {
            frame: Self::nominal(rate) * 3600,
            drop_frame: false,
        }
    }

    /// Check it as the timecode of a frame at `rate`: a number within the day, and dropping
    /// frames only at a rate that does. `what` names it where it is refused.
    ///
    /// # Errors
    /// [`OpError::OutOfRange`] of `what`.
    pub fn check(&self, rate: Rate, what: &'static str) -> Result<(), OpError> {
        let fits = (!self.drop_frame || Self::drops_at(rate))
            && (0..Self::frames_a_day(rate, self.drop_frame)).contains(&self.frame);
        if fits {
            Ok(())
        } else {
            Err(OpError::OutOfRange { what })
        }
    }

    /// The timecode of the frame `frames` after this one, within the day: past its end it
    /// goes on from `00:00:00:00`, and before its start from its end.
    #[must_use]
    pub fn after(&self, frames: i64, rate: Rate) -> Timecode {
        let day = i128::from(Self::frames_a_day(rate, self.drop_frame));
        let frame = (i128::from(self.frame) + i128::from(frames)).rem_euclid(day);
        Timecode {
            // A frame of a day, which an `i64` holds.
            frame: i64::try_from(frame).unwrap_or(0),
            drop_frame: self.drop_frame,
        }
    }

    /// It as it is written at `rate`: `HH:MM:SS:FF`, with a `;` before the frames where it
    /// drops frames and the rate does, and as many digits of frames as the rate needs (three
    /// above 100 frames a second). A number out of the day is written as the one within it.
    #[must_use]
    pub fn text(&self, rate: Rate) -> String {
        let fps = Self::nominal(rate);
        let drop_frame = self.drop_frame && Self::drops_at(rate);
        let mut number = self.frame.rem_euclid(Self::frames_a_day(rate, drop_frame));
        if drop_frame {
            // The numbers passed over before this frame are put back, so that it is counted
            // as timecode that drops none is.
            let dropped = Self::dropped(rate);
            let a_minute = fps * 60 - dropped;
            let ten_minutes = fps * 600 - dropped * 9;
            let (whole, rest) = (number / ten_minutes, number % ten_minutes);
            number += dropped * 9 * whole;
            if rest >= dropped {
                number += dropped * ((rest - dropped) / a_minute);
            }
        }
        let (seconds, frames) = (number / fps, number % fps);
        let separator = if drop_frame { ';' } else { ':' };
        let width = if fps > 100 { 3 } else { 2 };
        format!(
            "{:02}:{:02}:{:02}{separator}{frames:0width$}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    }

    /// The timecode that `text` writes at `rate`: `HH:MM:SS:FF`, or `HH:MM:SS;FF` for one
    /// that drops frames, as libav writes the `timecode` of a file. None where it is not one:
    /// other characters, an hour from 24 on, a minute or a second from 60 on, or more frames
    /// than a second has. One written with a `;` at a rate that drops no frames is read as
    /// not dropping any. A number that drop-frame timecode passes over (`00:01:00;00`) is read
    /// as the one before the gap that it would be counted to.
    #[must_use]
    pub fn parse(text: &str, rate: Rate) -> Option<Timecode> {
        let text = text.trim();
        let (clock, frames) = text.rsplit_once([':', ';'])?;
        let drop_frame = text[clock.len()..].starts_with(';') && Self::drops_at(rate);
        let mut parts = clock.split(':');
        let number = |part: Option<&str>, digits: std::ops::RangeInclusive<usize>| {
            let part = part?;
            (digits.contains(&part.len()) && part.bytes().all(|b| b.is_ascii_digit()))
                .then(|| part.parse::<i64>().ok())
                .flatten()
        };
        let hours = number(parts.next(), 2..=2)?;
        let minutes = number(parts.next(), 2..=2)?;
        let seconds = number(parts.next(), 2..=2)?;
        let frames = number(Some(frames), 2..=3)?;
        let fps = Self::nominal(rate);
        if parts.next().is_some() || hours >= 24 || minutes >= 60 || seconds >= 60 || frames >= fps
        {
            return None;
        }
        let mut frame = ((hours * 60 + minutes) * 60 + seconds) * fps + frames;
        if drop_frame {
            let minutes = hours * 60 + minutes;
            frame -= Self::dropped(rate) * (minutes - minutes / 10);
        }
        Some(Timecode { frame, drop_frame })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rate(num: u32, den: u32) -> Rate {
        Rate { num, den }
    }

    const NTSC: Rate = rate(30000, 1001);
    const NTSC_60: Rate = rate(60000, 1001);

    fn drop(frame: i64) -> Timecode {
        Timecode {
            frame,
            drop_frame: true,
        }
    }

    fn plain(frame: i64) -> Timecode {
        Timecode {
            frame,
            drop_frame: false,
        }
    }

    #[test]
    fn a_second_of_timecode_has_the_rate_rounded_to_a_whole_number_of_frames() {
        assert_eq!(Timecode::nominal(rate(25, 1)), 25);
        assert_eq!(Timecode::nominal(NTSC), 30);
        assert_eq!(Timecode::nominal(rate(24000, 1001)), 24);
        assert_eq!(Timecode::nominal(NTSC_60), 60);
        assert_eq!(Timecode::nominal(rate(120_000, 1001)), 120);
        assert_eq!(Timecode::nominal(rate(1, 3)), 1);
    }

    #[test]
    fn only_29_97_and_its_whole_multiples_drop_frames() {
        for dropping in [NTSC, NTSC_60, rate(120_000, 1001), rate(60000, 2002)] {
            assert!(Timecode::drops_at(dropping), "{dropping:?}");
        }
        for whole in [
            rate(24000, 1001),
            rate(25, 1),
            rate(30, 1),
            rate(60, 1),
            rate(48000, 1001),
            rate(15000, 1001),
        ] {
            assert!(!Timecode::drops_at(whole), "{whole:?}");
        }
    }

    #[test]
    fn a_new_timeline_starts_at_one_hour_at_its_rate() {
        assert_eq!(Timecode::hour(rate(24, 1)), plain(86400));
        assert_eq!(Timecode::hour(rate(25, 1)), plain(90000));
        assert_eq!(Timecode::hour(NTSC), plain(108_000));
        assert_eq!(Timecode::hour(rate(24000, 1001)), plain(86400));
        assert_eq!(Timecode::hour(NTSC).text(NTSC), "01:00:00:00");
    }

    #[test]
    fn timecode_that_drops_no_frames_counts_whole_seconds_of_frames() {
        assert_eq!(plain(0).text(rate(25, 1)), "00:00:00:00");
        assert_eq!(plain(25 * 3661 + 7).text(rate(25, 1)), "01:01:01:07");
        assert_eq!(plain(30).text(NTSC), "00:00:01:00");
        assert_eq!(plain(1800).text(NTSC), "00:01:00:00");
        assert_eq!(plain(120 * 61 + 119).text(rate(120, 1)), "00:01:01:119");
    }

    #[test]
    fn drop_frame_timecode_passes_over_two_numbers_a_minute_but_each_tenth() {
        // SMPTE ST 12-1: 00:00:59;29 is followed by 00:01:00;02.
        assert_eq!(drop(1799).text(NTSC), "00:00:59;29");
        assert_eq!(drop(1800).text(NTSC), "00:01:00;02");
        // The tenth minute keeps its first numbers.
        assert_eq!(drop(17981).text(NTSC), "00:09:59;29");
        assert_eq!(drop(17982).text(NTSC), "00:10:00;00");
        assert_eq!(drop(17982 + 1800).text(NTSC), "00:11:00;02");
        // An hour of it is an hour of the clock: 107892 frames of 29.97.
        assert_eq!(drop(107_892).text(NTSC), "01:00:00;00");
        // At 59.94 it passes over four.
        assert_eq!(drop(3599).text(NTSC_60), "00:00:59;59");
        assert_eq!(drop(3600).text(NTSC_60), "00:01:00;04");
        assert_eq!(drop(215_784).text(NTSC_60), "01:00:00;00");
    }

    #[test]
    fn a_timecode_is_read_back_as_the_number_that_writes_it() {
        for (rate, dropping) in [
            (rate(25, 1), false),
            (rate(24000, 1001), false),
            (NTSC, false),
            (NTSC, true),
            (NTSC_60, true),
            (rate(120_000, 1001), true),
        ] {
            let day = Timecode::frames_a_day(rate, dropping);
            // Every frame about the minutes of the first hours, and a stride through the day.
            let near = (0..=3 * 60).flat_map(|minute| {
                let at = minute * Timecode::nominal(rate) * 60;
                (at - 200..at + 200).filter(|frame| (0..day).contains(frame))
            });
            for frame in near.chain((0..day).step_by(7919)).chain([day - 1]) {
                let code = Timecode {
                    frame,
                    drop_frame: dropping,
                };
                let text = code.text(rate);
                assert_eq!(
                    Timecode::parse(&text, rate),
                    Some(code),
                    "{text} at {rate:?}"
                );
            }
        }
    }

    #[test]
    fn the_timecode_of_a_file_is_read_as_libav_writes_it() {
        assert_eq!(
            Timecode::parse("01:00:00:00", rate(25, 1)),
            Some(plain(90000))
        );
        assert_eq!(Timecode::parse("01:00:00;00", NTSC), Some(drop(107_892)));
        assert_eq!(Timecode::parse("00:59:59;28", NTSC), Some(drop(107_890)));
        assert_eq!(
            Timecode::parse("10:20:30:12", rate(25, 1)),
            Some(plain(930_762))
        );
        // A `;` at a rate that drops no frames says nothing.
        assert_eq!(
            Timecode::parse("01:00:00;00", rate(25, 1)),
            Some(plain(90000))
        );
        // A number that is passed over is the one that it would be counted to.
        assert_eq!(Timecode::parse("00:01:00;00", NTSC), Some(drop(1798)));
        for wrong in [
            "",
            "01:00:00",
            "1:00:00:00",
            "01:00:00:0",
            "24:00:00:00",
            "00:60:00:00",
            "00:00:60:00",
            "00:00:00:25",
            "-0:00:00:00",
            "00:00:00:00:00",
            "aa:00:00:00",
            "00;00;00;00",
        ] {
            assert_eq!(Timecode::parse(wrong, rate(25, 1)), None, "{wrong:?}");
        }
    }

    #[test]
    fn a_day_of_timecode_ends_where_it_began() {
        assert_eq!(Timecode::frames_a_day(rate(25, 1), false), 2_160_000);
        assert_eq!(Timecode::frames_a_day(NTSC, false), 2_592_000);
        assert_eq!(Timecode::frames_a_day(NTSC, true), 2_589_408);
        assert_eq!(drop(2_589_407).text(NTSC), "23:59:59;29");
        assert_eq!(drop(2_589_407).after(1, NTSC), drop(0));
        assert_eq!(plain(0).after(-1, rate(25, 1)), plain(2_159_999));
        assert_eq!(
            plain(90000).after(125, rate(25, 1)).text(rate(25, 1)),
            "01:00:05:00"
        );
        // A number out of the day is written as the one within it.
        assert_eq!(plain(2_160_000 + 26).text(rate(25, 1)), "00:00:01:01");
    }

    #[test]
    fn a_timecode_is_checked_against_its_rate() {
        let what = "start_timecode";
        assert!(plain(0).check(rate(25, 1), what).is_ok());
        assert!(plain(2_159_999).check(rate(25, 1), what).is_ok());
        assert!(drop(107_892).check(NTSC, what).is_ok());
        for (code, rate) in [
            (plain(-1), rate(25, 1)),
            (plain(2_160_000), rate(25, 1)),
            (drop(0), rate(25, 1)),
            (drop(0), rate(24000, 1001)),
            (drop(2_589_408), NTSC),
        ] {
            assert_eq!(
                code.check(rate, what),
                Err(OpError::OutOfRange { what }),
                "{code:?} at {rate:?}"
            );
        }
    }

    #[test]
    fn a_timecode_is_written_and_read_and_drop_frame_may_be_left_out() {
        let code: Timecode = serde_json::from_str(r#"{"frame": 90000}"#).unwrap();
        assert_eq!(code, plain(90000));
        assert_eq!(
            serde_json::to_string(&drop(107_892)).unwrap(),
            r#"{"frame":107892,"drop_frame":true}"#
        );
        assert!(serde_json::from_str::<Timecode>(r#"{"frame": 0, "drop": true}"#).is_err());
        assert!(Timecode::ZERO.is_zero() && !drop(0).is_zero() && !plain(1).is_zero());
    }
}

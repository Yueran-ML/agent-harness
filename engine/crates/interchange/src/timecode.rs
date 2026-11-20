//! Timecode (SMPTE ST 12-1, once SMPTE 12M): the frames of a timeline or of a source numbered as
//! hours, minutes, seconds and frames, as an EDL writes them and as every editor shows them.
//!
//! # The numbers
//!
//! A timecode numbers its frames at a whole count a second, its base: 24 for a rate of 24 or of
//! 23.976 frames a second, 25 for 25, 30 for 30 or 29.97, and so on ([`Counting::of`]). At a rate
//! of the NTSC family (a whole rate times 1000/1001) a second of timecode therefore lasts a
//! little more than a second: an hour of timecode at 29.97 frames a second lasts 3.6 seconds
//! more than an hour.
//!
//! Non-drop timecode numbers every frame, one after another. Drop-frame timecode, which is for
//! 29.97 frames a second (and 59.94, with twice as many numbers), leaves numbers out so that it
//! keeps with the clock: the frame numbers 00 and 01 (00 to 03 at 59.94) of the first second of
//! every minute, but for the minutes 00, 10, 20, 30, 40 and 50. No frame is dropped: a minute
//! that leaves two numbers out has 1798 frames, ten minutes have 17982 and an hour 107892,
//! which last 3599.9964 seconds. It is written with a semicolon before its frames,
//! `01:00:00;00`, and non-drop timecode with colons alone.
//!
//! Timecode goes round in 24 hours: the frame after `23:59:59:29` is `00:00:00:00`
//! ([`Counting::frames_a_day`]), and the number of a frame before the first is counted back
//! from there.
//!
//! # Whose counting it is
//!
//! The project is written with the timecode of the model (`columbina_model::timecode`), and the
//! numbers are counted there: which frame a timecode numbers, which numbers drop-frame leaves
//! out, and how many frames a day has. What is here is what the files of other editors need
//! beside it: a timecode as its four numbers ([`Timecode`]), read however it is written (one
//! digit or more, colons or semicolons), a rate that is written loosely (2997/100) counted as
//! the rate that it means, and what is wrong with a timecode told ([`TimecodeError`]).

use std::fmt;
use std::str::FromStr;

use columbina_model::{Rate, Timecode as Number};

/// Why a timecode cannot be counted or read.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum TimecodeError {
    /// The rate is neither a whole count of frames a second nor one of the NTSC family.
    #[error("timecode is not counted at {num}/{den} frames a second")]
    Rate {
        /// The frames in `den` seconds.
        num: u32,
        /// The seconds that `num` frames last.
        den: u32,
    },
    /// Drop-frame timecode was asked for at a rate that has none: it is of 29.97 frames a
    /// second and its multiples.
    #[error("drop-frame timecode is not counted at {num}/{den} frames a second")]
    NoDropFrame {
        /// The frames in `den` seconds.
        num: u32,
        /// The seconds that `num` frames last.
        den: u32,
    },
    /// The text is not four numbers with colons or semicolons between them.
    #[error("{0:?} is not a timecode")]
    Syntax(String),
    /// A number of the timecode is more than it may be: hours of 24 or more, minutes or seconds
    /// of 60 or more, or frames of the base or more.
    #[error("the timecode {0} has {1} that are not counted")]
    Range(Timecode, &'static str),
    /// The timecode is one of the numbers that drop-frame timecode leaves out.
    #[error("the timecode {0} is one that drop-frame timecode leaves out")]
    Dropped(Timecode),
}

/// A timecode: hours, minutes, seconds and frames. It is written `HH:MM:SS:FF`, with a
/// semicolon before the frames where it is drop-frame.
///
/// It is read from the same form ([`FromStr`]), in which any of the three separators may be a
/// colon or a semicolon and each number is of one digit or more; it is drop-frame where the
/// last separator is a semicolon. Whether its numbers are ones that a rate counts is for the
/// [`Counting`] of that rate to say.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Timecode {
    /// The hours, from 0 to 23.
    pub hours: u32,
    /// The minutes, from 0 to 59.
    pub minutes: u32,
    /// The seconds, from 0 to 59.
    pub seconds: u32,
    /// The frames, from 0 to one less than the base.
    pub frames: u32,
    /// Whether it is written as drop-frame timecode is.
    pub drop_frame: bool,
}

impl fmt::Display for Timecode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let separator = if self.drop_frame { ';' } else { ':' };
        write!(
            f,
            "{:02}:{:02}:{:02}{separator}{:02}",
            self.hours, self.minutes, self.seconds, self.frames
        )
    }
}

impl FromStr for Timecode {
    type Err = TimecodeError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let wrong = || TimecodeError::Syntax(text.to_owned());
        let mut numbers = [0_u32; 4];
        let mut last_separator = ':';
        let mut rest = text.trim();
        for (place, number) in numbers.iter_mut().enumerate() {
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            if digits == 0 {
                return Err(wrong());
            }
            *number = rest[..digits].parse().map_err(|_| wrong())?;
            rest = &rest[digits..];
            if place < 3 {
                let mut after = rest.chars();
                match after.next() {
                    Some(separator @ (':' | ';')) => last_separator = separator,
                    _ => return Err(wrong()),
                }
                rest = after.as_str();
            }
        }
        if !rest.is_empty() {
            return Err(wrong());
        }
        let [hours, minutes, seconds, frames] = numbers;
        Ok(Self {
            hours,
            minutes,
            seconds,
            frames,
            drop_frame: last_separator == ';',
        })
    }
}

/// How the frames of a rate are numbered: at what base, and which numbers are left out.
///
/// The counting itself is the model's ([`columbina_model::Timecode`]), which the project is
/// written with: this says which rates are counted, reads a timecode as the files of other
/// editors write one, and says what is wrong with one that is not counted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Counting {
    /// The rate that is counted at, exactly: a whole count of frames a second, or that count
    /// times 1000/1001, whichever way the rate was written.
    rate: Rate,
    /// The frames that are numbered in a second of timecode.
    base: u32,
    /// Whether numbers are left out at the start of a minute.
    drop_frame: bool,
}

impl Counting {
    /// How the frames of `rate` are numbered, as drop-frame timecode where `drop_frame`.
    ///
    /// The base is the whole count nearest the rate. A rate is counted where it is whole (24,
    /// 25, 30, 50, 60) or of the NTSC family, its base times 1000/1001 (23.976, 29.97, 59.94), to
    /// within one part in ten thousand, so that 2997/100 is counted as 30000/1001 is.
    ///
    /// # Errors
    /// The rate is neither ([`TimecodeError::Rate`]), or `drop_frame` is asked of a rate that
    /// has none ([`TimecodeError::NoDropFrame`]): drop-frame timecode is of the rates of the
    /// NTSC family whose base is 30 or a multiple of it.
    pub fn of(rate: Rate, drop_frame: bool) -> Result<Self, TimecodeError> {
        let (num, den) = (u64::from(rate.num), u64::from(rate.den));
        let refused = TimecodeError::Rate {
            num: rate.num,
            den: rate.den,
        };
        if den == 0 {
            return Err(refused);
        }
        let nearest = (2 * num + den) / (2 * den);
        let Some(base) = u32::try_from(nearest).ok().filter(|base| *base > 0) else {
            return Err(refused);
        };
        let whole = num % den == 0;
        // The rate times 1001, and what that is where the rate is the base times 1000/1001.
        let (times, family) = (num * 1001, nearest * 1000 * den);
        let ntsc = !whole && times.abs_diff(family) * 10_000 <= family;
        if !whole && !ntsc {
            return Err(refused);
        }
        // The rate as the model counts it: exactly whole, or exactly of the family.
        let exact = if whole {
            Rate { num: base, den: 1 }
        } else {
            let Some(thousand) = base.checked_mul(1000) else {
                return Err(refused);
            };
            Rate {
                num: thousand,
                den: 1001,
            }
        };
        if Number::nominal(exact) != i64::from(base) {
            return Err(refused);
        }
        if drop_frame && !Number::drops_at(exact) {
            return Err(TimecodeError::NoDropFrame {
                num: rate.num,
                den: rate.den,
            });
        }
        Ok(Self {
            rate: exact,
            base,
            drop_frame,
        })
    }

    /// The frames that are numbered in a second of timecode: 30 at 29.97 frames a second.
    #[must_use]
    pub fn base(self) -> u32 {
        self.base
    }

    /// Whether it is drop-frame timecode.
    #[must_use]
    pub fn is_drop_frame(self) -> bool {
        self.drop_frame
    }

    /// The frames of 24 hours of timecode, after which it begins again at `00:00:00:00`:
    /// 2592000 at a base of 30, and 2589408 where that is drop-frame.
    #[must_use]
    pub fn frames_a_day(self) -> i64 {
        Number::frames_a_day(self.rate, self.drop_frame)
    }

    /// The number of frame `frame` as the model keeps a timecode.
    fn number(self, frame: i64) -> Number {
        Number {
            frame,
            drop_frame: self.drop_frame,
        }
    }

    /// The timecode of frame `frame`, the frame `00:00:00:00` being 0. A frame of a day later
    /// has the timecode of the same frame of the first day, and one before the first is
    /// numbered back from the end of the day.
    #[must_use]
    pub fn timecode(self, frame: i64) -> Timecode {
        // What the model writes is four numbers, which are read as any timecode is.
        self.number(frame)
            .text(self.rate)
            .parse()
            .unwrap_or(Timecode {
                hours: 0,
                minutes: 0,
                seconds: 0,
                frames: 0,
                drop_frame: self.drop_frame,
            })
    }

    /// The frame that `timecode` numbers, from 0 for `00:00:00:00` to one less than
    /// [`Counting::frames_a_day`]. How the timecode is written, with a colon or a semicolon
    /// before its frames, says nothing here: a file that says that its timecode is drop-frame
    /// and writes it with colons is read as it says.
    ///
    /// # Errors
    /// A number of the timecode is more than it may be ([`TimecodeError::Range`]), or the
    /// timecode is one that drop-frame timecode leaves out ([`TimecodeError::Dropped`]).
    pub fn frame(self, timecode: Timecode) -> Result<i64, TimecodeError> {
        let Timecode {
            hours,
            minutes,
            seconds,
            frames,
            ..
        } = timecode;
        let fields = [
            (hours, 24, "hours"),
            (minutes, 60, "minutes"),
            (seconds, 60, "seconds"),
            (frames, self.base, "frames"),
        ];
        if let Some((_, _, name)) = fields.iter().find(|(number, limit, _)| number >= limit) {
            return Err(TimecodeError::Range(timecode, name));
        }
        // As the model writes one at this rate, which it then reads.
        let separator = if self.drop_frame { ';' } else { ':' };
        let width = if self.base > 100 { 3 } else { 2 };
        let written = format!("{hours:02}:{minutes:02}:{seconds:02}{separator}{frames:0width$}");
        let Some(read) = Number::parse(&written, self.rate) else {
            return Err(TimecodeError::Range(timecode, "frames"));
        };
        // A number that drop-frame timecode leaves out is read as the one before it, which is
        // written otherwise.
        if read.text(self.rate) != written {
            return Err(TimecodeError::Dropped(timecode));
        }
        Ok(read.frame)
    }

    /// The timecode of frame `frame` as it is written: [`Counting::timecode`].
    #[must_use]
    pub fn format(self, frame: i64) -> String {
        self.timecode(frame).to_string()
    }

    /// The frame that the timecode written in `text` numbers: [`Counting::frame`] of it.
    ///
    /// # Errors
    /// The text is not a timecode ([`TimecodeError::Syntax`]), or it is not one that this rate
    /// counts, as [`Counting::frame`] says.
    pub fn parse(self, text: &str) -> Result<i64, TimecodeError> {
        self.frame(text.parse()?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rate(num: u32, den: u32) -> Rate {
        Rate { num, den }
    }

    fn non_drop(num: u32, den: u32) -> Counting {
        Counting::of(rate(num, den), false).unwrap()
    }

    fn drop_frame(num: u32, den: u32) -> Counting {
        Counting::of(rate(num, den), true).unwrap()
    }

    /// Each frame with its timecode: the one is the other's, both ways.
    fn agree(counting: Counting, vectors: &[(i64, &str)]) {
        for &(frame, text) in vectors {
            assert_eq!(counting.format(frame), text, "frame {frame}");
            assert_eq!(counting.parse(text), Ok(frame), "timecode {text}");
        }
    }

    #[test]
    fn each_rate_is_counted_at_the_whole_count_nearest_it() {
        let bases = [
            ((24000, 1001), 24),
            ((24, 1), 24),
            ((25, 1), 25),
            ((30000, 1001), 30),
            ((30, 1), 30),
            ((50, 1), 50),
            ((60000, 1001), 60),
            ((60, 1), 60),
            ((48, 1), 48),
            ((120_000, 1001), 120),
            // The rates of the NTSC family as they are often written.
            ((2997, 100), 30),
            ((23976, 1000), 24),
            ((5994, 100), 60),
        ];
        for ((num, den), base) in bases {
            let counting = non_drop(num, den);
            assert_eq!(counting.base(), base, "{num}/{den}");
            assert!(!counting.is_drop_frame());
        }
    }

    #[test]
    fn a_rate_that_is_neither_whole_nor_of_the_ntsc_family_is_refused() {
        for (num, den) in [(25, 2), (1, 3), (24000, 1002), (30, 0), (0, 1)] {
            assert_eq!(
                Counting::of(rate(num, den), false),
                Err(TimecodeError::Rate { num, den }),
                "{num}/{den}"
            );
        }
    }

    #[test]
    fn drop_frame_is_of_29_97_and_its_multiples_alone() {
        assert!(drop_frame(30000, 1001).is_drop_frame());
        assert!(drop_frame(60000, 1001).is_drop_frame());
        assert!(drop_frame(120_000, 1001).is_drop_frame());
        assert!(drop_frame(2997, 100).is_drop_frame());
        let none = [
            (24000, 1001),
            (24, 1),
            (25, 1),
            (30, 1),
            (60, 1),
            (48000, 1001),
        ];
        for (num, den) in none {
            assert_eq!(
                Counting::of(rate(num, den), true),
                Err(TimecodeError::NoDropFrame { num, den }),
                "{num}/{den}"
            );
        }
    }

    #[test]
    fn non_drop_timecode_numbers_every_frame() {
        let twenty_four = [
            (0, "00:00:00:00"),
            (23, "00:00:00:23"),
            (24, "00:00:01:00"),
            (1439, "00:00:59:23"),
            (1440, "00:01:00:00"),
            (86399, "00:59:59:23"),
            (86400, "01:00:00:00"),
            (2_073_599, "23:59:59:23"),
        ];
        agree(non_drop(24, 1), &twenty_four);
        // 23.976 frames a second is numbered as 24 is.
        agree(non_drop(24000, 1001), &twenty_four);
        agree(
            non_drop(25, 1),
            &[
                (24, "00:00:00:24"),
                (25, "00:00:01:00"),
                (90000, "01:00:00:00"),
            ],
        );
        // 29.97 frames a second, non-drop: 107892 frames, an hour of the clock, are numbered
        // 3.6 seconds short of an hour.
        agree(
            non_drop(30000, 1001),
            &[
                (1799, "00:00:59:29"),
                (1800, "00:01:00:00"),
                (107_892, "00:59:56:12"),
                (108_000, "01:00:00:00"),
            ],
        );
        agree(
            non_drop(50, 1),
            &[
                (49, "00:00:00:49"),
                (50, "00:00:01:00"),
                (180_000, "01:00:00:00"),
            ],
        );
        agree(
            non_drop(60, 1),
            &[
                (59, "00:00:00:59"),
                (3600, "00:01:00:00"),
                (216_000, "01:00:00:00"),
            ],
        );
    }

    #[test]
    fn drop_frame_leaves_two_numbers_out_at_each_minute_but_every_tenth() {
        agree(
            drop_frame(30000, 1001),
            &[
                (0, "00:00:00;00"),
                (29, "00:00:00;29"),
                (30, "00:00:01;00"),
                // The first minute is whole, and the second begins at ;02.
                (1799, "00:00:59;29"),
                (1800, "00:01:00;02"),
                (1801, "00:01:00;03"),
                (1828, "00:01:01;00"),
                // A minute that leaves two numbers out has 1798 frames.
                (3597, "00:01:59;29"),
                (3598, "00:02:00;02"),
                (5396, "00:03:00;02"),
                (16183, "00:08:59;29"),
                (16184, "00:09:00;02"),
                // The tenth minute leaves none out: ten minutes are 17982 frames.
                (17981, "00:09:59;29"),
                (17982, "00:10:00;00"),
                (17983, "00:10:00;01"),
                (19781, "00:10:59;29"),
                (19782, "00:11:00;02"),
                (35963, "00:19:59;29"),
                (35964, "00:20:00;00"),
                (53946, "00:30:00;00"),
                (71928, "00:40:00;00"),
                (89910, "00:50:00;00"),
                (107_891, "00:59:59;29"),
                (107_892, "01:00:00;00"),
                (109_692, "01:01:00;02"),
                (1_078_920, "10:00:00;00"),
                (2_589_407, "23:59:59;29"),
            ],
        );
    }

    #[test]
    fn drop_frame_at_59_94_leaves_four_numbers_out() {
        agree(
            drop_frame(60000, 1001),
            &[
                (0, "00:00:00;00"),
                (3599, "00:00:59;59"),
                (3600, "00:01:00;04"),
                (7195, "00:01:59;59"),
                (7196, "00:02:00;04"),
                (35963, "00:09:59;59"),
                (35964, "00:10:00;00"),
                (39563, "00:10:59;59"),
                (39564, "00:11:00;04"),
                (215_784, "01:00:00;00"),
                (5_178_815, "23:59:59;59"),
            ],
        );
    }

    #[test]
    fn the_numbers_that_drop_frame_leaves_out_are_no_timecode() {
        let thirty = drop_frame(30000, 1001);
        let left_out = [
            "00:01:00;00",
            "00:01:00;01",
            "00:09:00;01",
            "13:27:00;00",
            "23:59:00;01",
        ];
        for text in left_out {
            let timecode: Timecode = text.parse().unwrap();
            assert_eq!(
                thirty.parse(text),
                Err(TimecodeError::Dropped(timecode)),
                "{text}"
            );
        }
        let numbered = [
            "00:00:00;00",
            "00:10:00;01",
            "00:01:00;02",
            "00:01:01;00",
            "12:30:00;00",
        ];
        for text in numbered {
            assert!(thirty.parse(text).is_ok(), "{text}");
        }
        let sixty = drop_frame(60000, 1001);
        assert!(sixty.parse("00:01:00;03").is_err());
        assert!(sixty.parse("00:01:00;04").is_ok());
        // Non-drop timecode has them all.
        assert_eq!(non_drop(30000, 1001).parse("00:01:00:00"), Ok(1800));
    }

    #[test]
    fn timecode_goes_round_in_24_hours() {
        let cases = [
            (non_drop(24, 1), 2_073_600, "23:59:59:23"),
            (non_drop(25, 1), 2_160_000, "23:59:59:24"),
            (non_drop(30000, 1001), 2_592_000, "23:59:59:29"),
            (drop_frame(30000, 1001), 2_589_408, "23:59:59;29"),
            (non_drop(60, 1), 5_184_000, "23:59:59:59"),
            (drop_frame(60000, 1001), 5_178_816, "23:59:59;59"),
        ];
        for (counting, day, last) in cases {
            assert_eq!(counting.frames_a_day(), day);
            assert_eq!(counting.format(day - 1), last);
            assert_eq!(counting.timecode(day), counting.timecode(0));
            assert_eq!(counting.format(day + 1), counting.format(1));
            assert_eq!(counting.format(-1), last);
            assert_eq!(counting.timecode(-day), counting.timecode(0));
            assert_eq!(counting.format(3 * day + 77), counting.format(77));
        }
    }

    /// The numbers of a timecode, in the order that they count in.
    fn numbers(timecode: Timecode) -> [u32; 4] {
        [
            timecode.hours,
            timecode.minutes,
            timecode.seconds,
            timecode.frames,
        ]
    }

    #[test]
    fn every_frame_of_a_day_has_a_timecode_of_its_own_that_gives_it_back() {
        for counting in [
            drop_frame(30000, 1001),
            drop_frame(60000, 1001),
            non_drop(24000, 1001),
            non_drop(25, 1),
        ] {
            let mut before: Option<Timecode> = None;
            let mut left_out = 0_i64;
            for frame in 0..counting.frames_a_day() {
                let timecode = counting.timecode(frame);
                assert_eq!(counting.frame(timecode), Ok(frame));
                if let Some(before) = before {
                    assert!(numbers(before) < numbers(timecode), "frame {frame}");
                    // The frame after the last of a second is numbered 0, or what the minute
                    // leaves out.
                    if timecode.frames < before.frames {
                        left_out += i64::from(timecode.frames);
                    } else {
                        assert_eq!(timecode.frames, before.frames + 1, "frame {frame}");
                    }
                }
                before = Some(timecode);
            }
            // Every number of the day is a frame or is left out.
            let all = 86400 * i64::from(counting.base());
            assert_eq!(counting.frames_a_day() + left_out, all);
        }
    }

    #[test]
    fn drop_frame_keeps_with_the_clock() {
        #[allow(
            clippy::cast_precision_loss,
            reason = "counts of frames well below 2^53"
        )]
        let seconds = |frame: i64| frame as f64 * 1001.0 / 30000.0;
        let counting = drop_frame(30000, 1001);
        for hours in 1..24_u32 {
            let frame = counting.parse(&format!("{hours:02}:00:00;00")).unwrap();
            let clock = f64::from(hours) * 3600.0;
            // Within two frames in each hour, and a tenth of a second in a day.
            assert!((seconds(frame) - clock).abs() < 0.1, "{hours} hours");
        }
        // Non-drop timecode is 3.6 seconds late in each hour.
        let late = seconds(non_drop(30000, 1001).parse("01:00:00:00").unwrap()) - 3600.0;
        assert!((late - 3.6).abs() < 1e-9);
    }

    #[test]
    fn a_timecode_is_written_and_read_with_its_separators() {
        let timecode = Timecode {
            hours: 1,
            minutes: 2,
            seconds: 3,
            frames: 4,
            drop_frame: false,
        };
        assert_eq!(timecode.to_string(), "01:02:03:04");
        assert_eq!("01:02:03:04".parse(), Ok(timecode));
        assert_eq!(" 1:2:3:4 ".parse(), Ok(timecode));
        let dropping = Timecode {
            drop_frame: true,
            ..timecode
        };
        assert_eq!(dropping.to_string(), "01:02:03;04");
        assert_eq!("01:02:03;04".parse(), Ok(dropping));
        assert_eq!("01;02;03;04".parse(), Ok(dropping));
        // Only the separator before the frames says that it is drop-frame.
        assert_eq!("01;02;03:04".parse(), Ok(timecode));
        // A base of 100 or more has frames of three digits.
        let fast = non_drop(120, 1);
        assert_eq!(fast.format(119), "00:00:00:119");
        assert_eq!(fast.parse("00:00:01:007"), Ok(127));
    }

    #[test]
    fn what_is_not_a_timecode_is_refused() {
        for text in [
            "",
            "01:02:03",
            "01:02:03:04:05",
            "01:02:03:",
            "01::03:04",
            "01:02:03.04",
            "-1:02:03:04",
            "01:02:03:4a",
            "01 :02:03:04",
            "99999999999:00:00:00",
        ] {
            assert_eq!(
                text.parse::<Timecode>(),
                Err(TimecodeError::Syntax(text.to_owned())),
                "{text:?}"
            );
        }
    }

    #[test]
    fn a_number_beyond_what_the_rate_counts_is_refused() {
        let counting = non_drop(30, 1);
        for (text, field) in [
            ("24:00:00:00", "hours"),
            ("00:60:00:00", "minutes"),
            ("00:00:60:00", "seconds"),
            ("00:00:00:30", "frames"),
        ] {
            let timecode: Timecode = text.parse().unwrap();
            assert_eq!(
                counting.parse(text),
                Err(TimecodeError::Range(timecode, field)),
                "{text}"
            );
        }
        assert_eq!(non_drop(60, 1).parse("00:00:00:30"), Ok(30));
    }

    #[test]
    fn a_timecode_written_with_colons_is_read_as_its_rate_counts() {
        // As in an EDL that says DROP FRAME and writes colons.
        assert_eq!(drop_frame(30000, 1001).parse("00:01:00:02"), Ok(1800));
        assert_eq!(non_drop(30000, 1001).parse("00:01:00;02"), Ok(1802));
    }
}

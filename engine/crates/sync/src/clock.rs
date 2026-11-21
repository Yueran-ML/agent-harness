//! Recordings laid against each other by what each says of where it lies on the clock, or by a
//! point set on each: nothing but sums, in the same [`Alignment`] that the sound gives.
//!
//! # The clock of a recording
//!
//! A file with a picture says the timecode of its first frame, the number of that frame from
//! `00:00:00:00` at the rate of its picture ([`Timecode`]). A Broadcast Wave file of a recorder
//! says how many samples after midnight its first sample was taken (its time reference). Both
//! are a time since midnight: `frame · den / num` seconds of a rate of `num / den` frames a
//! second, and `samples / rate` seconds. So a camera at 25 frames a second, one at 29.97 and
//! a recorder at 48000 samples a second, all set from one clock, are laid by the difference
//! of those times, whatever their rates.
//!
//! The time is that of the frames counted, not of the digits shown: at 23.976 frames a second
//! a second of timecode lasts 1.001 seconds, and so does the second of a recorder that is set
//! to that rate, so the two agree; and timecode that drops frames counts every frame, and
//! passes over numbers only where it is written.
//!
//! A shoot that runs past midnight has recordings whose clocks started again from nought: of
//! the lags a day apart, the one at which the two run together longest is taken.
//!
//! # Flicks
//!
//! Times of other scales are brought to one: [`FLICKS`], 705600000 to the second, which
//! divides by 8000, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000 and 192000 samples
//! a second and by 24, 25, 30, 50, 60, 100 and 120 frames a second and their 1000/1001, so
//! that a lag of any of them is a whole number of it. A time of another scale is rounded to
//! the nearest, less than a nanosecond off.

use columbina_model::{Facts, Rate, Time, Timecode};

use crate::align::{Alignment, Method};

/// The units of a second that lags between recordings of other rates are counted in.
pub const FLICKS: u32 = 705_600_000;

/// `numerator / denominator`, which is above 0, to the nearest whole number, a half upwards.
fn rounded(numerator: i128, denominator: i128) -> i128 {
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

/// A count that an `i64` holds, or the most or the least that it does.
fn held(count: i128) -> i64 {
    i64::try_from(count).unwrap_or(if count < 0 { i64::MIN } else { i64::MAX })
}

/// A time in [`FLICKS`], to the nearest.
#[must_use]
pub fn flicks_of(time: Time) -> i64 {
    held(rounded(
        i128::from(time.ticks) * i128::from(FLICKS),
        i128::from(time.scale.max(1)),
    ))
}

/// A time in ticks of `scale` to the second, to the nearest: a lag in the ticks of a source.
#[must_use]
pub fn in_scale(time: Time, scale: u32) -> Time {
    let scale = scale.max(1);
    let ticks = rounded(
        i128::from(time.ticks) * i128::from(scale),
        i128::from(time.scale.max(1)),
    );
    Time {
        ticks: held(ticks),
        scale,
    }
}

/// Where a recording says that its start lies on the clock (see the module's doc).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// The timecode of its first frame, at the rate of its picture.
    Timecode {
        /// The timecode.
        timecode: Timecode,
        /// The rate of its picture.
        rate: Rate,
    },
    /// How long after midnight its first sample was taken: the time reference of a Broadcast
    /// Wave file, samples at the rate of its sound.
    Reference(Time),
}

impl Clock {
    /// The clock of media, from its facts: the timecode of its picture, else the time
    /// reference of its sound. None of media that says neither.
    #[must_use]
    pub fn of_facts(facts: &Facts) -> Option<Clock> {
        if let (Some(timecode), Some(video)) = (facts.timecode, facts.video.as_ref()) {
            return Some(Clock::Timecode {
                timecode,
                rate: video.rate,
            });
        }
        facts.time_reference.map(Clock::Reference)
    }

    /// The time since midnight, in [`FLICKS`].
    #[must_use]
    pub fn flicks(self) -> i64 {
        match self {
            Clock::Timecode { timecode, rate } => frames_in_flicks(timecode.frame, rate),
            Clock::Reference(time) => flicks_of(time),
        }
    }

    /// How long its day lasts, in [`FLICKS`]: 24 hours of timecode at its rate, which at
    /// 29.97 frames a second without dropping frames are 86.4 s more than a day; a day of a
    /// time reference.
    #[must_use]
    pub fn day(self) -> i64 {
        match self {
            Clock::Timecode { timecode, rate } => {
                frames_in_flicks(Timecode::frames_a_day(rate, timecode.drop_frame), rate)
            }
            Clock::Reference(_) => 86400 * i64::from(FLICKS),
        }
    }
}

/// How long `frames` frames of `rate` last, in [`FLICKS`], to the nearest.
fn frames_in_flicks(frames: i64, rate: Rate) -> i64 {
    held(rounded(
        i128::from(frames) * i128::from(rate.den) * i128::from(FLICKS),
        i128::from(rate.num.max(1)),
    ))
}

/// How long two recordings run together, of which the second starts `lag` after the first
/// and which last `first` and `second`: in [`FLICKS`], nothing where they do not.
#[must_use]
pub fn overlap(lag: Time, first: Time, second: Time) -> Time {
    let lag = flicks_of(lag);
    let from = lag.max(0);
    let to = flicks_of(first).min(lag.saturating_add(flicks_of(second)));
    Time {
        ticks: to.saturating_sub(from).max(0),
        scale: FLICKS,
    }
}

/// The alignment of two recordings by their clocks: the second starts after the first by the
/// difference of what they say, in [`FLICKS`]. Where the clock of either may have passed
/// midnight between them, of the lags a day of the second apart the one at which they run
/// together longest is taken, given how long each lasts; where they run together at none, the
/// plain difference. So recordings that never ran together are still laid as the clock says,
/// as the clips of one camera are: [`overlap`] says whether they do.
#[must_use]
pub fn by_timecode(
    first: Clock,
    first_lasts: Time,
    second: Clock,
    second_lasts: Time,
) -> Alignment {
    let plain = second.flicks().saturating_sub(first.flicks());
    let day = second.day();
    let together = |lag: i64| {
        let lag = Time {
            ticks: lag,
            scale: FLICKS,
        };
        overlap(lag, first_lasts, second_lasts).ticks
    };
    let mut lag = plain;
    for other in [plain.saturating_add(day), plain.saturating_sub(day)] {
        if together(other) > together(lag) {
            lag = other;
        }
    }
    Alignment {
        method: Method::Timecode,
        lag: Time {
            ticks: lag,
            scale: FLICKS,
        },
        confidence: 1.0,
        sound: None,
    }
}

/// The alignment of two recordings by a point set on each, a place in its own source: by
/// their In points ([`Method::In`]) or their Out points ([`Method::Out`]), which are to lie
/// at one moment. The second starts after the first by how much further into the first its
/// point lies than that of the second into the second, in [`FLICKS`].
#[must_use]
pub fn by_mark(method: Method, first: Time, second: Time) -> Alignment {
    Alignment {
        method,
        lag: Time {
            ticks: flicks_of(first).saturating_sub(flicks_of(second)),
            scale: FLICKS,
        },
        confidence: 1.0,
        sound: None,
    }
}

/// Where a recording is put on a timeline that counts whole frames.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Framed {
    /// The frame of the timeline that its clip starts at: the first frame that starts no
    /// earlier than the recording does.
    pub frame: i64,
    /// How much of the start of the recording is passed over, so that what is heard at that
    /// frame is what was recorded then: less than a frame, in [`FLICKS`]. It is added to the
    /// place of the source that the clip starts from.
    pub skip: Time,
}

/// The frame of a timeline of `rate` that a recording placed at `at` starts at, and what of
/// its start is passed over ([`Framed`]): the place is rounded up to a whole frame, since a
/// clip cannot start before its source does, and the rest is kept in the source.
#[must_use]
pub fn framed(at: Time, rate: Rate) -> Framed {
    let at = flicks_of(at);
    // A frame lasts den · FLICKS / num: the first frame at or after `at`.
    let per_frame = i128::from(rate.den.max(1)) * i128::from(FLICKS);
    let frame = -(-i128::from(at) * i128::from(rate.num.max(1))).div_euclid(per_frame);
    let frame = held(frame);
    Framed {
        frame,
        skip: Time {
            ticks: frames_in_flicks(frame, rate).saturating_sub(at).max(0),
            scale: FLICKS,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const fn rate(num: u32, den: u32) -> Rate {
        Rate { num, den }
    }

    const fn time(ticks: i64, scale: u32) -> Time {
        Time { ticks, scale }
    }

    fn code(frame: i64, drop_frame: bool, rate: Rate) -> Clock {
        Clock::Timecode {
            timecode: Timecode { frame, drop_frame },
            rate,
        }
    }

    const SECOND: i64 = 705_600_000;

    #[test]
    fn the_usual_rates_of_samples_and_of_frames_divide_a_second_of_flicks() {
        for samples in [
            8000, 16000, 22050, 24000, 32000, 44100, 48000, 88200, 96000, 192_000,
        ] {
            assert_eq!(flicks_of(time(1, samples)) * i64::from(samples), SECOND);
        }
        for frames in [24, 25, 30, 48, 50, 60, 100, 120] {
            assert_eq!(
                frames_in_flicks(1, rate(frames, 1)) * i64::from(frames),
                SECOND
            );
            // And their 1000/1001: 1001 frames last 1000 times a frame of the whole rate.
            assert_eq!(
                frames_in_flicks(1, rate(frames * 1000, 1001)) * i64::from(frames) * 1000,
                SECOND * 1001
            );
        }
    }

    #[test]
    fn a_time_of_another_scale_is_the_nearest_flick_and_comes_back_as_it_was() {
        // 1/15360 of a second is 45937.5 flicks: a half upwards.
        assert_eq!(flicks_of(time(1, 15360)), 45938);
        assert_eq!(flicks_of(time(-1, 15360)), -45937);
        assert_eq!(flicks_of(time(15360, 15360)), SECOND);
        for ticks in [-7_000_001, -1, 0, 1, 2, 999, 123_456_789] {
            let there = time(flicks_of(time(ticks, 15360)), FLICKS);
            assert_eq!(in_scale(there, 15360), time(ticks, 15360));
        }
        assert_eq!(in_scale(time(48000, 48000), 90000), time(90000, 90000));
    }

    #[test]
    fn recordings_of_other_rates_set_from_one_clock_are_laid_by_their_times_since_midnight() {
        // 10:00:00:00 at 25 frames a second, and a recorder started 2.5 s later.
        let camera = code(900_000, false, rate(25, 1));
        let recorder = Clock::Reference(time(36_002 * 48000 + 24000, 48000));
        let minute = time(60, 1);
        let aligned = by_timecode(camera, minute, recorder, minute);
        assert_eq!(aligned.method, Method::Timecode);
        assert_eq!(aligned.lag, time(SECOND * 5 / 2, FLICKS));
        assert!(aligned.sound.is_none() && (aligned.confidence - 1.0).abs() < 1e-12);
        // And the other way about.
        let back = by_timecode(recorder, minute, camera, minute);
        assert_eq!(back.lag, time(-SECOND * 5 / 2, FLICKS));
        // They run together for 57.5 s.
        assert_eq!(
            overlap(aligned.lag, minute, minute),
            time(SECOND * 115 / 2, FLICKS)
        );
    }

    #[test]
    fn timecode_is_the_time_of_the_frames_counted_at_the_rate_of_the_picture() {
        // An hour of timecode at 23.976 frames a second lasts 3603.6 s, as that of a camera
        // at 29.97 that drops no frames does: both an hour in, they start together.
        let film = code(86400, false, rate(24000, 1001));
        let video = code(108_000, false, rate(30000, 1001));
        let short = time(10, 1);
        assert_eq!(by_timecode(film, short, video, short).lag.ticks, 0);
        assert_eq!(film.flicks(), SECOND / 10 * 36036);
        // Timecode that drops frames counts every frame: 01:00:00;00 is frame 107892, an hour
        // of the clock to within 3.6 ms.
        let dropping = code(107_892, true, rate(30000, 1001));
        let whole = code(90000, false, rate(25, 1));
        let apart = by_timecode(whole, short, dropping, short).lag.ticks;
        assert_eq!(apart, -SECOND / 1000 * 36 / 10);
    }

    #[test]
    fn of_clocks_that_passed_midnight_the_lag_at_which_the_two_run_together_is_taken() {
        let fps = rate(25, 1);
        let hour = time(3600, 1);
        // The first starts at 23:30:00:00 and the second at 00:10:00:00 of the next day.
        let late = code(25 * 84_600, false, fps);
        let early = code(25 * 600, false, fps);
        let aligned = by_timecode(late, hour, early, hour);
        assert_eq!(aligned.lag, time(2400 * SECOND, FLICKS));
        let back = by_timecode(early, hour, late, hour);
        assert_eq!(back.lag, time(-2400 * SECOND, FLICKS));
        // Recordings that never run together are laid as the clock says.
        let short = time(60, 1);
        let never = by_timecode(late, short, early, short);
        assert_eq!(never.lag, time(-84_000 * SECOND, FLICKS));
        assert_eq!(overlap(never.lag, short, short).ticks, 0);
        // A day of a time reference is a day of the clock, and one of timecode at 29.97
        // without dropping frames 86.4 s more.
        assert_eq!(Clock::Reference(time(0, 48000)).day(), 86400 * SECOND);
        assert_eq!(
            code(0, false, rate(30000, 1001)).day(),
            86400 * SECOND + SECOND / 10 * 864
        );
        assert_eq!(
            code(0, true, rate(30000, 1001)).day(),
            frames_in_flicks(2_589_408, rate(30000, 1001))
        );
    }

    #[test]
    fn points_set_on_two_recordings_lie_at_one_moment() {
        // The clap is 12 s into the first and 3.5 s into the second, of other scales.
        let aligned = by_mark(Method::In, time(12 * 15360, 15360), time(7 * 24000, 48000));
        assert_eq!(aligned.method, Method::In);
        assert_eq!(aligned.lag, time(SECOND * 17 / 2, FLICKS));
        let out = by_mark(Method::Out, time(90000, 90000), time(4 * 600, 600));
        assert_eq!(
            (out.method, out.lag),
            (Method::Out, time(-3 * SECOND, FLICKS))
        );
    }

    #[test]
    fn a_place_between_frames_starts_at_the_next_frame_and_passes_over_the_rest() {
        let fps = rate(25, 1);
        // 100 ms and a sample of 48000 into the timeline: frame 3 starts at 120 ms.
        let at = time(4801, 48000);
        let put = framed(at, fps);
        assert_eq!(put.frame, 3);
        assert_eq!(in_scale(put.skip, 48000), time(959, 48000));
        // On a frame, nothing is passed over.
        assert_eq!(
            framed(time(48000, 48000), fps),
            Framed {
                frame: 25,
                skip: time(0, FLICKS)
            }
        );
        // Before the start of the timeline frames are counted below nought, upwards still.
        let before = framed(time(-4801, 48000), fps);
        assert_eq!(before.frame, -2);
        assert_eq!(in_scale(before.skip, 48000), time(961, 48000));
        // At 29.97 frames a second a frame lasts 1001/30000 of a second.
        let ntsc = framed(time(1, 1), rate(30000, 1001));
        assert_eq!(ntsc.frame, 30);
        assert_eq!(in_scale(ntsc.skip, 30000), time(30, 30000));
    }

    #[test]
    fn media_says_its_clock_by_the_timecode_of_its_picture_or_the_time_reference_of_its_sound() {
        let mut facts = columbina_model::Project::sample().media[0].facts.clone();
        assert_eq!(Clock::of_facts(&facts), None);
        let picture = facts.video.as_ref().unwrap().rate;
        facts.timecode = Some(Timecode::hour(picture));
        assert_eq!(
            Clock::of_facts(&facts),
            Some(Clock::Timecode {
                timecode: Timecode::hour(picture),
                rate: picture
            })
        );
        facts.timecode = None;
        facts.video = None;
        facts.time_reference = Some(time(172_800_000, 48000));
        assert_eq!(
            Clock::of_facts(&facts),
            Some(Clock::Reference(time(172_800_000, 48000)))
        );
        assert_eq!(Clock::of_facts(&facts).unwrap().flicks(), 3600 * SECOND);
    }
}

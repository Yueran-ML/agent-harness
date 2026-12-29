//! The search of the AI Music Editor (video spec §15.7, the research §3.9; Reference Manual 20,
//! p. 977): where a piece of music is cut so that it lasts as long as asked, by jumps from one bar
//! to another that sounds like it, the original's ending kept.
//!
//! - **Beats and bars.** A [`Music`] is the beats of a piece within the stretch of its media that
//!   a clip plays (seconds of media time), which of them are downbeats, and where the stretch
//!   begins and ends. Its last bar begins at its last downbeat.
//! - **What each beat sounds like.** [`Features`] takes the piece's sound, mono, a block at a time,
//!   and gives a vector for each beat: its chroma (the power of each of the twelve pitch classes,
//!   55 Hz to 5 kHz) and its cepstrum (twelve mel-frequency cepstral coefficients of 40 bands from
//!   30 Hz to 8 kHz, the first left out), each summed or averaged over the frames of the beat and
//!   made of length 1/√2, so that the vector of a beat that sounds at all is of length 1
//!   ([`VECTOR`] floats). Two beats are alike by the dot product of their vectors ([`likeness`]):
//!   the mean of the cosines of their chroma and of their cepstra.
//! - **Jumps.** The music may go on from one downbeat at another ([`Jump`]): onward, what lies
//!   between is skipped; back, it is played again. A jump is taken where the two downbeats are
//!   alike and so are the beats before them, the mean of the two likenesses at least [`SIMILAR`]
//!   (of a downbeat that is the first beat, its own likeness alone): what is heard about the seam
//!   is then what would have been heard without it ([`jumps`]).
//! - **Plans.** A plan plays the piece from its start, jumping now and then, to its end
//!   ([`plans`]). Its length is the piece's and what its jumps took away or added; the plans given
//!   are those whose length is within half a beat of the length asked (half the median interval of
//!   the beats), fewest jumps first, then the closest, then those of the likest jumps. Every jump
//!   lies between downbeats, and a plan plays on to the piece's end, so that every plan keeps the
//!   piece from its last downbeat to its end as it is: the original's ending (p. 977, "attempt to
//!   use the ending or fade of the original composition"). Only where fewer than the plans asked
//!   keep it are plans that cut the ending given after them: the piece then stops at a beat (at a
//!   downbeat where one is close enough), fewest jumps first again.
//!
//! The search is breadth first over the count of jumps. The states of one count are where the
//! last jump landed and what the jumps took away or added, one state of the likest jumps kept for
//! each landing and each quarter of a beat of length. A next jump leaves any downbeat after the
//! landing, so the jumps are taken in the order of where they leave, and the states that landed
//! before a jump leaves are merged by length alone. Nothing here reads a file or a clock.

use std::collections::BTreeMap;
use std::sync::Arc;

use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};

/// The least likeness of the two downbeats of a jump and of the beats before them.
pub const SIMILAR: f32 = 0.9;

/// The plans that the Music Editor offers (p. 977: "four versions of potential edits").
pub const MOST_PLANS: usize = 4;

/// The most jumps of a plan: the depth of the search.
pub const MOST_JUMPS: usize = 12;

/// The most states kept of one count of jumps, the likest first.
const MOST_STATES: usize = 200_000;

/// The samples a second that the sound of the music is taken at for its features: the rate that
/// its beats are found at too (Beat This's).
pub const RATE: u32 = 22_050;

/// The samples of a frame of the features (93 ms at [`RATE`]).
pub const FRAME: usize = 2048;

/// The samples from one frame to the next (23 ms at [`RATE`]).
pub const HOP: usize = 512;

/// The pitch classes of the chroma.
pub const PITCHES: usize = 12;

/// The coefficients of the cepstrum, the first (the level) left out.
pub const CEPSTRA: usize = 12;

/// The floats of a beat's vector: its chroma, then its cepstrum.
pub const VECTOR: usize = PITCHES + CEPSTRA;

/// The mel bands of the cepstrum, and the frequencies that they span.
const BANDS: usize = 40;
const LOWEST_HZ: f64 = 30.0;
const HIGHEST_HZ: f64 = 8000.0;

/// The frequencies that the chroma takes.
const LOWEST_PITCH_HZ: f64 = 55.0;
const HIGHEST_PITCH_HZ: f64 = 5000.0;

/// The least energy of a mel band, below which it is taken as this (−100 dB).
const FLOOR: f64 = 1e-10;

/// The length of a chroma or a cepstrum below which it is taken as nought.
const NOUGHT: f64 = 1e-6;

/// A piece of music as a clip plays it: the stretch of its media from `start` to `end`.
#[derive(Clone, Debug, PartialEq)]
pub struct Music {
    /// The times of its beats, in seconds of its media, in order, each from `start` and before
    /// `end`.
    pub beats: Vec<f64>,
    /// Which beats are downbeats, the first beats of bars: indices into `beats`, in order.
    pub downbeats: Vec<usize>,
    /// Where it begins in its media, in seconds.
    pub start: f64,
    /// Where it ends in its media, in seconds.
    pub end: f64,
}

impl Music {
    /// The music of the stretch from `start` to `end` (seconds of media) of media whose beats are
    /// `beats_us` (microseconds of media time, in order) and whose downbeats are `downbeats`
    /// (indices into them): those within the stretch. Of media whose downbeats are not told (the
    /// beats that the DSP finds), every `meter`th beat from the first of the media is taken for a
    /// downbeat (every 4th where `meter` is neither 3 nor 4).
    #[must_use]
    pub fn within(beats_us: &[i64], downbeats: &[u32], meter: u8, start: f64, end: f64) -> Music {
        let seconds = |beat: i64| beat as f64 / 1e6;
        let first = beats_us.partition_point(|beat| seconds(*beat) < start);
        let last = beats_us
            .partition_point(|beat| seconds(*beat) < end)
            .max(first);
        let beats: Vec<f64> = beats_us[first..last]
            .iter()
            .map(|beat| seconds(*beat))
            .collect();
        let bar = if matches!(meter, 3 | 4) {
            usize::from(meter)
        } else {
            4
        };
        let mut told: Vec<usize> = if downbeats.is_empty() {
            (first..last).filter(|at| at.is_multiple_of(bar)).collect()
        } else {
            downbeats
                .iter()
                .map(|at| *at as usize)
                .filter(|at| (first..last).contains(at))
                .collect()
        };
        told.sort_unstable();
        told.dedup();
        Music {
            beats,
            downbeats: told.into_iter().map(|at| at - first).collect(),
            start,
            end,
        }
    }

    /// How long it lasts, in seconds.
    #[must_use]
    pub fn length(&self) -> f64 {
        self.end - self.start
    }

    /// Half the median interval of its beats: how close to the length asked a plan comes. Nought
    /// of fewer than two beats.
    #[must_use]
    pub fn half_beat(&self) -> f64 {
        let mut intervals: Vec<f64> = self
            .beats
            .windows(2)
            .map(|pair| pair[1] - pair[0])
            .filter(|interval| *interval > 0.0)
            .collect();
        if intervals.is_empty() {
            return 0.0;
        }
        intervals.sort_by(f64::total_cmp);
        let middle = intervals.len() / 2;
        let median = if intervals.len().is_multiple_of(2) {
            f64::midpoint(intervals[middle - 1], intervals[middle])
        } else {
            intervals[middle]
        };
        median / 2.0
    }

    /// Where its last bar begins: its last downbeat.
    #[must_use]
    pub fn last_bar(&self) -> Option<f64> {
        self.downbeats
            .last()
            .and_then(|at| self.beats.get(*at))
            .copied()
    }

    /// The time of beat `at`; its start for none.
    fn time(&self, at: Option<usize>) -> f64 {
        at.and_then(|at| self.beats.get(at))
            .copied()
            .unwrap_or(self.start)
    }
}

/// A jump of a plan: the music goes on from downbeat `from` at downbeat `to` (indices into the
/// beats of its [`Music`]), onward to skip or back to play again.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Jump {
    /// The beat at which the music leaves: what is before it is played, it is not.
    pub from: usize,
    /// The beat at which the music goes on.
    pub to: usize,
    /// How alike the two are, with the beats before them (see the module).
    pub likeness: f32,
}

/// A way of cutting the music to a length.
#[derive(Clone, Debug, PartialEq)]
pub struct Plan {
    /// The stretches of the media played one after another, each `[from, to)` in seconds of the
    /// media: the first from the music's start, each next from where a jump landed, and the last
    /// to the music's end (or to the beat where the plan cuts it).
    pub pieces: Vec<[f64; 2]>,
    /// Its jumps, in the order played.
    pub jumps: Vec<Jump>,
    /// How long it lasts, in seconds.
    pub length: f64,
    /// Whether it keeps the original's ending: it plays on to the music's end.
    pub ending: bool,
}

/// How alike two beats are: the dot product of their vectors, from −1 to 1 (1 for two that are
/// the same; see the module).
#[must_use]
pub fn likeness(one: &[f32; VECTOR], other: &[f32; VECTOR]) -> f32 {
    one.iter().zip(other).map(|(a, b)| a * b).sum()
}

/// The jumps of `music` whose beats sound as `vectors` say (one for each beat): from every
/// downbeat to every other that is alike, with the beats before them, by at least [`SIMILAR`];
/// in the order of where they leave, then of where they land.
#[must_use]
pub fn jumps(music: &Music, vectors: &[[f32; VECTOR]]) -> Vec<Jump> {
    let alike = |one: usize, other: usize| match (vectors.get(one), vectors.get(other)) {
        (Some(one), Some(other)) => likeness(one, other),
        _ => 0.0,
    };
    let mut found = Vec::new();
    for &from in &music.downbeats {
        for &to in &music.downbeats {
            if from == to {
                continue;
            }
            let here = alike(from, to);
            let likeness = if from == 0 || to == 0 {
                here
            } else {
                f32::midpoint(here, alike(from - 1, to - 1))
            };
            if likeness >= SIMILAR {
                found.push(Jump { from, to, likeness });
            }
        }
    }
    found
}

/// The plans of `music` by `jumps` (as [`jumps`] finds them) that last `target` seconds within
/// half a beat, at most `most` of them (see the module): those that keep the ending, fewest jumps
/// first, then, where fewer than `most` do, those that cut it.
#[must_use]
pub fn plans(music: &Music, jumps: &[Jump], target: f64, most: usize) -> Vec<Plan> {
    planned(music, jumps, target, most, &mut || true).unwrap_or_default()
}

/// Plan with cooperative cancellation during expansion and candidate ranking.
pub fn planned(
    music: &Music,
    jumps: &[Jump],
    target: f64,
    most: usize,
    going: &mut dyn FnMut() -> bool,
) -> Option<Vec<Plan>> {
    let reach = music.half_beat();
    if most == 0 || music.length() <= 0.0 || !target.is_finite() {
        return Some(Vec::new());
    }
    let mut search = Search::new(music, jumps, target, reach);
    let mut chosen: Vec<Plan> = Vec::new();
    let mut count = 0;
    loop {
        if !going() {
            return None;
        }
        chosen.extend(search.endings(count));
        if chosen.len() >= most || count == MOST_JUMPS || !search.deeper(going) {
            break;
        }
        count += 1;
    }
    if chosen.len() < most {
        for count in 0..search.levels.len() {
            if !going() {
                return None;
            }
            chosen.extend(search.cuts(count));
            if chosen.len() >= most {
                break;
            }
        }
    }
    if !going() {
        return None;
    }
    let mut distinct = Vec::<Plan>::new();
    let mut similar = Vec::new();
    for plan in chosen {
        if distinct.iter().any(|other| {
            other.ending == plan.ending
                && other.jumps.len() == plan.jumps.len()
                && other
                    .jumps
                    .iter()
                    .zip(&plan.jumps)
                    .all(|(a, b)| a.from.abs_diff(b.from) <= 4 && a.to + b.from == b.to + a.from)
        }) {
            similar.push(plan);
        } else {
            distinct.push(plan);
            if distinct.len() == most {
                break;
            }
        }
    }
    distinct.extend(similar.into_iter().take(most - distinct.len()));
    Some(distinct)
}

/// A state of the search: where its last jump landed (none for the music's start), what its
/// jumps took away (below nought) or added, in seconds, the sum of their likenesses, and the
/// state of one jump fewer with the jump taken from it.
#[derive(Clone, Copy, Debug)]
struct State {
    at: Option<usize>,
    shift: f64,
    likeness: f64,
    before: Option<(usize, usize)>,
}

/// A plan found of a state: how far its length is from the length asked, the likeness of its
/// jumps, its state among those of its count of jumps, and the beat it stops at where it cuts
/// the ending.
#[derive(Clone, Copy, Debug)]
struct Candidate {
    off: f64,
    likeness: f64,
    state: usize,
    stop: Option<f64>,
}

/// The search of the plans of a piece of music (see the module).
struct Search<'a> {
    music: &'a Music,
    jumps: Vec<Jump>,
    /// The states of each count of jumps, from none.
    levels: Vec<Vec<State>>,
    target: f64,
    /// Half a beat: how close to `target` a plan's length comes.
    reach: f64,
    /// The width of the bins of length that the states are kept in: a quarter of a beat.
    width: f64,
    /// The least and the most that the jumps of a state kept take away or add.
    lowest: f64,
    highest: f64,
}

impl<'a> Search<'a> {
    /// The search of `music` by `jumps` for `target` seconds within `reach`.
    fn new(music: &'a Music, jumps: &[Jump], target: f64, reach: f64) -> Search<'a> {
        let mut jumps: Vec<Jump> = jumps
            .iter()
            .filter(|jump| {
                jump.from != jump.to && jump.from < music.beats.len() && jump.to < music.beats.len()
            })
            .copied()
            .collect();
        jumps.sort_by_key(|jump| (jump.from, jump.to));
        let wanted = target - music.length();
        let span = music.length();
        Search {
            music,
            jumps,
            levels: vec![vec![State {
                at: None,
                shift: 0.0,
                likeness: 0.0,
                before: None,
            }]],
            target,
            reach,
            width: reach / 2.0,
            lowest: wanted.min(0.0) - span - reach,
            highest: wanted.max(0.0) + span + reach,
        }
    }

    /// The bin of a length.
    fn bin(&self, shift: f64) -> i64 {
        (shift / self.width).round() as i64
    }

    /// The states of one jump more than the last count's; whether there are any.
    fn deeper(&mut self, going: &mut dyn FnMut() -> bool) -> bool {
        if self.jumps.is_empty() || self.width <= 0.0 {
            return false;
        }
        let Some(last) = self.levels.last() else {
            return false;
        };
        if last.is_empty() {
            return false;
        }
        let mut order: Vec<usize> = (0..last.len()).collect();
        order.sort_by(|one, other| {
            let one = self.music.time(last[*one].at);
            let other = self.music.time(last[*other].at);
            one.total_cmp(&other)
        });
        // The likest state of each bin of length among those that landed before the jump leaves.
        let mut merged: BTreeMap<i64, usize> = BTreeMap::new();
        let mut next: Vec<State> = Vec::new();
        let mut placed: BTreeMap<(usize, i64), usize> = BTreeMap::new();
        let mut taken = 0;
        for (index, jump) in self.jumps.iter().enumerate() {
            if !going() {
                return false;
            }
            let leaves = self.music.beats[jump.from];
            while taken < order.len() && self.music.time(last[order[taken]].at) < leaves {
                let state = order[taken];
                let bin = self.bin(last[state].shift);
                if merged
                    .get(&bin)
                    .is_none_or(|kept| last[*kept].likeness < last[state].likeness)
                {
                    merged.insert(bin, state);
                }
                taken += 1;
            }
            let lands = self.music.beats[jump.to];
            for (step, &state) in merged.values().enumerate() {
                if step % 512 == 0 && !going() {
                    return false;
                }
                let shift = last[state].shift + leaves - lands;
                if shift < self.lowest || shift > self.highest {
                    continue;
                }
                let made = State {
                    at: Some(jump.to),
                    shift,
                    likeness: last[state].likeness + f64::from(jump.likeness),
                    before: Some((state, index)),
                };
                let key = (jump.to, self.bin(shift));
                match placed.get(&key) {
                    Some(kept) if next[*kept].likeness >= made.likeness => {}
                    Some(kept) => next[*kept] = made,
                    None => {
                        placed.insert(key, next.len());
                        next.push(made);
                    }
                }
            }
        }
        if next.len() > MOST_STATES {
            next.sort_by(|one, other| other.likeness.total_cmp(&one.likeness));
            next.truncate(MOST_STATES);
        }
        let grew = !next.is_empty();
        self.levels.push(next);
        grew
    }

    /// The plans of `count` jumps that keep the ending and last the length asked, the closest
    /// first (by quarters of a beat), then those of the likest jumps.
    fn endings(&self, count: usize) -> Vec<Plan> {
        let Some(states) = self.levels.get(count) else {
            return Vec::new();
        };
        let length = self.music.length();
        let found: Vec<Candidate> = states
            .iter()
            .enumerate()
            .map(|(at, state)| Candidate {
                off: (length + state.shift - self.target).abs(),
                likeness: state.likeness,
                state: at,
                stop: None,
            })
            .filter(|candidate| candidate.off <= self.reach)
            .collect();
        self.ranked(count, found)
    }

    /// The plans of `count` jumps that cut the ending at a beat after the last landing so that
    /// they last the length asked, ranked as [`Search::endings`] ranks them.
    fn cuts(&self, count: usize) -> Vec<Plan> {
        let Some(states) = self.levels.get(count) else {
            return Vec::new();
        };
        let found: Vec<Candidate> = states
            .iter()
            .enumerate()
            .filter_map(|(at, state)| {
                let landed = self.music.time(state.at);
                let wanted = self.target - state.shift + self.music.start;
                let stop = self.stop_near(wanted, landed)?;
                Some(Candidate {
                    off: (stop - self.music.start + state.shift - self.target).abs(),
                    likeness: state.likeness,
                    state: at,
                    stop: Some(stop),
                })
            })
            .collect();
        self.ranked(count, found)
    }

    /// The beat to stop at nearest to `wanted`, after `landed` and before the music's end, and
    /// within half a beat of it: a downbeat where one is, else any beat.
    fn stop_near(&self, wanted: f64, landed: f64) -> Option<f64> {
        let music = self.music;
        let fits =
            |time: f64| time > landed && time < music.end && (time - wanted).abs() <= self.reach;
        let nearest = |times: &mut dyn Iterator<Item = f64>| {
            times
                .filter(|time| fits(*time))
                .min_by(|one, other| (one - wanted).abs().total_cmp(&(other - wanted).abs()))
        };
        let mut downbeats = music
            .downbeats
            .iter()
            .filter_map(|at| music.beats.get(*at).copied());
        nearest(&mut downbeats).or_else(|| nearest(&mut music.beats.iter().copied()))
    }

    /// The plans of `found`, of states of `count` jumps: the closest first by quarters of a beat,
    /// then the likest, then in the order of their states.
    fn ranked(&self, count: usize, mut found: Vec<Candidate>) -> Vec<Plan> {
        let width = self.width.max(f64::MIN_POSITIVE);
        let near = |off: f64| (off / width).floor();
        found.sort_by(|one, other| {
            near(one.off)
                .total_cmp(&near(other.off))
                .then(other.likeness.total_cmp(&one.likeness))
                .then(one.state.cmp(&other.state))
        });
        found
            .into_iter()
            .map(|candidate| self.plan(count, candidate.state, candidate.stop))
            .collect()
    }

    /// The plan of state `at` of `count` jumps, stopped at `stop` where it cuts the ending.
    fn plan(&self, count: usize, at: usize, stop: Option<f64>) -> Plan {
        let mut taken: Vec<Jump> = Vec::with_capacity(count);
        let mut level = count;
        let mut index = at;
        while let Some((before, jump)) = self
            .levels
            .get(level)
            .and_then(|states| states.get(index))
            .and_then(|state| state.before)
        {
            taken.push(self.jumps[jump]);
            level = level.saturating_sub(1);
            index = before;
        }
        taken.reverse();
        let music = self.music;
        let mut pieces = Vec::with_capacity(taken.len() + 1);
        let mut from = music.start;
        for jump in &taken {
            pieces.push([from, music.beats[jump.from]]);
            from = music.beats[jump.to];
        }
        pieces.push([from, stop.unwrap_or(music.end)]);
        let length = pieces.iter().map(|[from, to]| to - from).sum();
        Plan {
            pieces,
            jumps: taken,
            length,
            ending: stop.is_none(),
        }
    }
}

/// A mel band of the cepstrum: the first bin of the spectrum that it takes, and the weight of
/// that bin and of each after it.
struct Band {
    first: usize,
    weights: Vec<f64>,
}

/// The features of the beats of a piece of music (see the module), taken from its sound a block
/// at a time, so that a long piece is never held whole: frame `k` is the samples from `k × HOP`
/// of those given, of the beat that its middle lies in.
pub struct Features {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// The pitch class of each bin of the spectrum, of those within the range of the chroma.
    pitches: Vec<Option<usize>>,
    bands: Vec<Band>,
    /// The cosines of the cepstrum: for each coefficient, those of the bands.
    cosines: Vec<[f64; BANDS]>,
    rate: f64,
    /// The time of the first sample given, in seconds of media.
    from: f64,
    beats: Vec<f64>,
    end: f64,
    /// The samples not framed yet, from the first of the next frame.
    held: Vec<f32>,
    /// The frames made.
    frames: usize,
    frame: Vec<f32>,
    spectrum: Vec<Complex32>,
    scratch: Vec<Complex32>,
    chroma: Vec<[f64; PITCHES]>,
    cepstra: Vec<[f64; CEPSTRA]>,
    counts: Vec<u32>,
}

impl Features {
    /// The features of the beats of `music`, of its sound at `rate` samples a second whose first
    /// sample given is at `from` seconds of media.
    #[must_use]
    pub fn new(rate: u32, from: f64, music: &Music) -> Features {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FRAME);
        let spectrum = fft.make_output_vec();
        let scratch = fft.make_scratch_vec();
        let rate = f64::from(rate.max(1));
        let beats = music.beats.clone();
        let count = beats.len();
        Features {
            fft,
            window: hann(),
            pitches: pitch_classes(rate),
            bands: mel_bands(rate),
            cosines: cosines(),
            rate,
            from,
            beats,
            end: music.end,
            held: Vec::with_capacity(FRAME * 2),
            frames: 0,
            frame: vec![0.0; FRAME],
            spectrum,
            scratch,
            chroma: vec![[0.0; PITCHES]; count],
            cepstra: vec![[0.0; CEPSTRA]; count],
            counts: vec![0; count],
        }
    }

    /// The next block of the sound, mono.
    pub fn push(&mut self, block: &[f32]) {
        self.held.extend_from_slice(block);
        let mut start = 0;
        while start + FRAME <= self.held.len() {
            self.take(start);
            start += HOP;
        }
        self.held.drain(..start);
    }

    /// The vector of each beat (see the module): nought where none of its frames was heard.
    #[must_use]
    pub fn finish(mut self) -> Vec<[f32; VECTOR]> {
        // The last frames reach past the sound into silence, so that its last samples are heard.
        self.push(&[0.0; FRAME / 2]);
        self.chroma
            .iter()
            .zip(&self.cepstra)
            .zip(&self.counts)
            .map(|((chroma, cepstrum), count)| {
                let count = f64::from((*count).max(1));
                let mut vector = [0.0_f32; VECTOR];
                scaled(chroma, &mut vector[..PITCHES]);
                scaled(&(*cepstrum).map(|sum| sum / count), &mut vector[PITCHES..]);
                vector
            })
            .collect()
    }

    /// The frame of the held samples from `start`.
    fn take(&mut self, start: usize) {
        let middle = self.from + (self.frames * HOP + FRAME / 2) as f64 / self.rate;
        self.frames += 1;
        let Some(beat) = self.beat_of(middle) else {
            return;
        };
        for ((sample, held), weight) in self
            .frame
            .iter_mut()
            .zip(&self.held[start..start + FRAME])
            .zip(&self.window)
        {
            *sample = held * weight;
        }
        if self
            .fft
            .process_with_scratch(&mut self.frame, &mut self.spectrum, &mut self.scratch)
            .is_err()
        {
            return;
        }
        let power: Vec<f64> = self
            .spectrum
            .iter()
            .map(|bin| f64::from(bin.norm_sqr()))
            .collect();
        for (bin, pitch) in self.pitches.iter().enumerate() {
            if let Some(pitch) = pitch {
                self.chroma[beat][*pitch] += power[bin];
            }
        }
        let levels: Vec<f64> = self
            .bands
            .iter()
            .map(|band| {
                let energy: f64 = band
                    .weights
                    .iter()
                    .zip(&power[band.first..])
                    .map(|(weight, power)| weight * power)
                    .sum();
                energy.max(FLOOR).ln()
            })
            .collect();
        for (coefficient, cosines) in self.cepstra[beat].iter_mut().zip(&self.cosines) {
            *coefficient += levels
                .iter()
                .zip(cosines)
                .map(|(level, cosine)| level * cosine)
                .sum::<f64>();
        }
        self.counts[beat] += 1;
    }

    /// The beat that the time `time` lies in; none before the first or from the end.
    fn beat_of(&self, time: f64) -> Option<usize> {
        let first = *self.beats.first()?;
        if time < first || time >= self.end {
            return None;
        }
        Some(self.beats.partition_point(|beat| *beat <= time) - 1)
    }
}

/// `values` made of length 1/√2 into `into`; nought where they are nought, or so near it that
/// what is left is the rounding of nought (the cepstrum of silence, whose bands are all at the
/// floor).
fn scaled(values: &[f64], into: &mut [f32]) {
    let length = values.iter().map(|value| value * value).sum::<f64>().sqrt();
    if length <= NOUGHT || !length.is_finite() {
        return;
    }
    let factor = std::f64::consts::FRAC_1_SQRT_2 / length;
    for (slot, value) in into.iter_mut().zip(values) {
        *slot = (value * factor) as f32;
    }
}

/// The periodic Hann window of a frame.
fn hann() -> Vec<f32> {
    (0..FRAME)
        .map(|at| {
            let turn = std::f64::consts::TAU * at as f64 / FRAME as f64;
            (0.5 - 0.5 * turn.cos()) as f32
        })
        .collect()
}

/// The pitch class of each bin of the spectrum at `rate` (C 0 to B 11, by the nearest semitone
/// of equal temperament about A 440 Hz), of the bins from [`LOWEST_PITCH_HZ`] to
/// [`HIGHEST_PITCH_HZ`].
fn pitch_classes(rate: f64) -> Vec<Option<usize>> {
    (0..=FRAME / 2)
        .map(|bin| {
            let frequency = bin as f64 * rate / FRAME as f64;
            if !(LOWEST_PITCH_HZ..=HIGHEST_PITCH_HZ).contains(&frequency) {
                return None;
            }
            let note = (12.0 * (frequency / 440.0).log2()).round() as i64 + 69;
            Some(note.rem_euclid(PITCHES as i64) as usize)
        })
        .collect()
}

/// The mel bands of the cepstrum at `rate`: [`BANDS`] triangles from [`LOWEST_HZ`] to
/// [`HIGHEST_HZ`], equally spaced on the mel scale, each rising from the middle of the band before
/// to its own and falling to that of the band after.
fn mel_bands(rate: f64) -> Vec<Band> {
    let mel = |hz: f64| 2595.0 * (1.0 + hz / 700.0).log10();
    let hz = |mel: f64| 700.0 * (10f64.powf(mel / 2595.0) - 1.0);
    let (low, high) = (mel(LOWEST_HZ), mel(HIGHEST_HZ));
    let edges: Vec<f64> = (0..BANDS + 2)
        .map(|at| hz(low + (high - low) * at as f64 / (BANDS + 1) as f64))
        .collect();
    let bin_hz = rate / FRAME as f64;
    (0..BANDS)
        .map(|band| {
            let (lower, middle, upper) = (edges[band], edges[band + 1], edges[band + 2]);
            let first = (lower / bin_hz).ceil() as usize;
            let last = ((upper / bin_hz).floor() as usize).min(FRAME / 2);
            let weights = (first..=last.max(first))
                .map(|bin| {
                    let frequency = bin as f64 * bin_hz;
                    if frequency <= middle {
                        ((frequency - lower) / (middle - lower)).max(0.0)
                    } else {
                        ((upper - frequency) / (upper - middle)).max(0.0)
                    }
                })
                .collect();
            Band {
                first: first.min(FRAME / 2),
                weights,
            }
        })
        .collect()
}

/// The cosines of the discrete cosine transform (of type II) that makes the cepstrum of the
/// levels of the bands: coefficients 1 to [`CEPSTRA`].
fn cosines() -> Vec<[f64; BANDS]> {
    (1..=CEPSTRA)
        .map(|coefficient| {
            let mut row = [0.0; BANDS];
            for (band, cosine) in row.iter_mut().enumerate() {
                *cosine = (std::f64::consts::PI * coefficient as f64 * (band as f64 + 0.5)
                    / BANDS as f64)
                    .cos();
            }
            row
        })
        .collect()
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, the guessed ones marked (every other number is counted from the
    //! beats given, exactly):
    //!
    //! | bound | value | guessed |
    //! |---|---|---|
    //! | likeness of two beats of one chord | at least 0.95 | yes |
    //! | likeness of beats of two chords of no pitch in common | below 0.8 | yes |

    use super::*;

    /// The beats of the test pieces: 120 a minute, half a second apart.
    const BEAT: f64 = 0.5;

    /// A piece of `bars` bars of 4/4 at 120 beats a minute from 0 (a bar of 2 s), its downbeats
    /// the first beat of each bar, ending a bar after its last downbeat.
    fn piece(bars: usize) -> Music {
        let beats: Vec<f64> = (0..bars * 4).map(|beat| beat as f64 * BEAT).collect();
        Music {
            beats,
            downbeats: (0..bars).map(|bar| bar * 4).collect(),
            start: 0.0,
            end: bars as f64 * 4.0 * BEAT,
        }
    }

    /// The vectors of the beats of `music` by the section of each bar (`sections[bar]`): the
    /// beats of one section the same, those of two sections not alike at all.
    fn by_sections(music: &Music, sections: &[usize]) -> Vec<[f32; VECTOR]> {
        (0..music.beats.len())
            .map(|beat| {
                let mut vector = [0.0; VECTOR];
                vector[sections[beat / 4] % VECTOR] = 1.0;
                vector
            })
            .collect()
    }

    /// Sixteen bars: A for four, B for four, A again for four, then C for four, the last.
    fn sections() -> Vec<usize> {
        vec![0, 0, 0, 0, 1, 1, 1, 1, 0, 0, 0, 0, 2, 2, 2, 2]
    }

    /// Whether `time` is the time of a downbeat of `music`.
    fn on_a_downbeat(music: &Music, time: f64) -> bool {
        music
            .downbeats
            .iter()
            .any(|at| (music.beats[*at] - time).abs() < 1e-9)
    }

    /// Check what every plan holds: its length within half a beat of `target`, made of its
    /// pieces; its jumps between downbeats, each where its piece ends and the next begins.
    fn holds(music: &Music, plan: &Plan, target: f64) {
        assert!(
            (plan.length - target).abs() <= music.half_beat() + 1e-9,
            "{plan:?} is not within half a beat of {target}"
        );
        let length: f64 = plan.pieces.iter().map(|[from, to]| to - from).sum();
        assert!((length - plan.length).abs() < 1e-9, "{plan:?}");
        assert_eq!(plan.pieces.len(), plan.jumps.len() + 1, "{plan:?}");
        for (at, jump) in plan.jumps.iter().enumerate() {
            assert!(music.downbeats.contains(&jump.from), "{plan:?}");
            assert!(music.downbeats.contains(&jump.to), "{plan:?}");
            assert!(on_a_downbeat(music, plan.pieces[at][1]), "{plan:?}");
            assert!(on_a_downbeat(music, plan.pieces[at + 1][0]), "{plan:?}");
            assert!(jump.likeness >= SIMILAR, "{plan:?}");
        }
        assert!((plan.pieces[0][0] - music.start).abs() < 1e-9, "{plan:?}");
    }

    /// Check that `plan` keeps the original's ending: its last piece plays from no later than the
    /// last downbeat to the end, untouched.
    fn keeps_the_ending(music: &Music, plan: &Plan) {
        let last = plan.pieces.last().copied().unwrap_or([0.0, 0.0]);
        let bar = music.last_bar().unwrap_or(music.start);
        assert!(plan.ending, "{plan:?}");
        assert!(
            last[0] <= bar + 1e-9,
            "{plan:?} begins its last piece after the last bar"
        );
        assert!(
            (last[1] - music.end).abs() < 1e-9,
            "{plan:?} does not play to the end"
        );
        for jump in &plan.jumps {
            assert!(music.beats[jump.from] <= bar + 1e-9, "{plan:?}");
            assert!(music.beats[jump.to] <= bar + 1e-9, "{plan:?}");
        }
    }

    #[test]
    fn half_a_beat_is_half_the_median_interval_of_the_beats() {
        let music = Music {
            beats: vec![0.0, 0.5, 1.0, 1.6],
            downbeats: vec![0],
            start: 0.0,
            end: 2.0,
        };
        assert!((music.half_beat() - 0.25).abs() < 1e-12);
        let one = Music {
            beats: vec![0.0],
            ..music.clone()
        };
        assert!(one.half_beat().abs() < 1e-12);
        assert_eq!(music.last_bar(), Some(0.0));
    }

    #[test]
    fn the_beats_within_a_stretch_are_taken_with_their_downbeats_or_every_bar_where_none_is_told() {
        let beats_us: Vec<i64> = (0..80).map(|beat| beat * 500_000).collect();
        let downbeats: Vec<u32> = (0..20).map(|bar| bar * 4).collect();
        let music = Music::within(&beats_us, &downbeats, 4, 10.2, 20.0);
        assert_eq!(music.beats.first().copied(), Some(10.5));
        assert_eq!(music.beats.last().copied(), Some(19.5));
        assert_eq!(music.beats.len(), 19);
        // The downbeats at 12, 14, 16 and 18 s: beats 3, 7, 11 and 15 of the stretch.
        assert_eq!(music.downbeats, [3, 7, 11, 15]);
        assert!((music.start - 10.2).abs() < 1e-12 && (music.end - 20.0).abs() < 1e-12);
        // Told none, every third beat of the media is one where the meter is 3: beats 21, 24, …
        let music = Music::within(&beats_us, &[], 3, 10.2, 20.0);
        assert_eq!(music.downbeats, [0, 3, 6, 9, 12, 15, 18]);
        // And every fourth where the meter is not told.
        let music = Music::within(&beats_us, &[], 0, 10.2, 20.0);
        assert_eq!(music.downbeats, [3, 7, 11, 15]);
    }

    #[test]
    fn a_jump_is_taken_only_between_downbeats_alike_with_the_beats_before_them() {
        let music = piece(16);
        let vectors = by_sections(&music, &sections());
        let found = jumps(&music, &vectors);
        let has = |from_bar: usize, to_bar: usize| {
            found
                .iter()
                .any(|jump| jump.from == from_bar * 4 && jump.to == to_bar * 4)
        };
        // Within the first A, its bars and the beats before them alike.
        assert!(has(1, 3) && has(3, 1));
        // From the second A to the first: alike too, bar 9's beat before in A as bar 1's is.
        assert!(has(9, 1) && has(1, 9));
        // The first bar of the second A follows B, unlike the bar after the first A's first.
        assert!(!has(8, 10) && !has(10, 8));
        // The very first beat is taken by its own likeness alone.
        assert!(has(8, 0) && has(0, 8));
        // Never between bars of two sections, nor from a bar to itself.
        assert!(!has(1, 5) && !has(12, 0) && !has(3, 3));
        for jump in &found {
            assert!(music.downbeats.contains(&jump.from) && music.downbeats.contains(&jump.to));
            assert!(jump.likeness >= SIMILAR);
        }
    }

    #[test]
    fn the_original_is_the_first_plan_where_its_own_length_is_asked() {
        let music = piece(16);
        let found = jumps(&music, &by_sections(&music, &sections()));
        let plans = plans(&music, &found, 32.0, MOST_PLANS);
        assert_eq!(plans.len(), MOST_PLANS);
        assert_eq!(plans[0].jumps, [] as [Jump; 0]);
        assert_eq!(plans[0].pieces, [[0.0, 32.0]]);
        for plan in &plans {
            holds(&music, plan, 32.0);
            keeps_the_ending(&music, plan);
        }
    }

    #[test]
    fn music_is_shortened_by_skipping_whole_bars_and_keeps_its_last_bar_to_the_end() {
        let music = piece(16);
        let found = jumps(&music, &by_sections(&music, &sections()));
        let plans = plans(&music, &found, 28.0, MOST_PLANS);
        assert_eq!(plans.len(), MOST_PLANS);
        for plan in &plans {
            holds(&music, plan, 28.0);
            keeps_the_ending(&music, plan);
            // Two bars skipped by one jump onward: the fewest that make it.
            assert_eq!(plan.jumps.len(), 1, "{plan:?}");
            assert!(plan.jumps[0].to > plan.jumps[0].from, "{plan:?}");
        }
    }

    #[test]
    fn music_is_lengthened_by_playing_bars_again_and_keeps_its_last_bar_to_the_end() {
        let music = piece(16);
        let found = jumps(&music, &by_sections(&music, &sections()));
        let plans = plans(&music, &found, 40.0, MOST_PLANS);
        assert_eq!(plans.len(), MOST_PLANS);
        for plan in &plans {
            holds(&music, plan, 40.0);
            keeps_the_ending(&music, plan);
            // No one jump adds four bars here: two are the fewest.
            assert_eq!(plan.jumps.len(), 2, "{plan:?}");
        }
        // Plans of a length not reached in whole bars come within half a beat all the same.
        let plans = plans_of(&music, &found, 40.2);
        for plan in &plans {
            holds(&music, plan, 40.2);
        }
    }

    /// The plans of `music` for `target`, as many as are offered.
    fn plans_of(music: &Music, found: &[Jump], target: f64) -> Vec<Plan> {
        plans(music, found, target, MOST_PLANS)
    }

    #[test]
    fn where_no_jump_reaches_the_length_the_plans_cut_the_ending_at_a_beat() {
        let music = piece(16);
        let found = jumps(&music, &by_sections(&music, &sections()));
        // 25 s is no whole count of bars from 32: no plan that keeps the ending lasts it.
        let plans = plans_of(&music, &found, 25.0);
        assert_eq!(plans.len(), MOST_PLANS);
        for plan in &plans {
            holds(&music, plan, 25.0);
            assert!(!plan.ending, "{plan:?}");
            let stop = plan.pieces.last().map_or(0.0, |piece| piece[1]);
            assert!(music.beats.iter().any(|beat| (beat - stop).abs() < 1e-9));
        }
        // The first stops the music itself at 25 s, with no jump.
        assert_eq!(plans[0].pieces, [[0.0, 25.0]]);
    }

    #[test]
    fn plans_that_cut_the_ending_come_only_after_those_that_keep_it() {
        let music = piece(16);
        // Bars 0 and 2 alike and bars 1 and 3 alike; every other bar like no other.
        let sections: Vec<usize> = vec![0, 1, 0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13];
        let found = jumps(&music, &by_sections(&music, &sections));
        let plans = plans_of(&music, &found, 28.0);
        assert_eq!(plans.len(), MOST_PLANS);
        // Only bar 1 to bar 3 shortens it by two bars with the ending kept.
        assert!(plans[0].ending);
        assert_eq!(plans[0].pieces, [[0.0, 2.0], [6.0, 32.0]]);
        keeps_the_ending(&music, &plans[0]);
        for plan in &plans[1..] {
            holds(&music, plan, 28.0);
            assert!(!plan.ending, "{plan:?}");
        }
        // The first that cuts it stops at the downbeat of 28 s, with no jump.
        assert_eq!(plans[1].pieces, [[0.0, 28.0]]);
    }

    #[test]
    fn music_with_no_jump_has_only_the_plans_that_need_none() {
        let music = piece(16);
        // Longer: nothing; shorter: the music cut at a beat.
        assert_eq!(plans_of(&music, &[], 40.0), [] as [Plan; 0]);
        let cut = plans_of(&music, &[], 20.0);
        assert_eq!(cut.len(), 1);
        assert_eq!(cut[0].pieces, [[0.0, 20.0]]);
        assert!(!cut[0].ending);
        let none = Music {
            beats: vec![],
            downbeats: vec![],
            ..music
        };
        assert_eq!(plans_of(&none, &[], 20.0), [] as [Plan; 0]);
    }

    /// `seconds` of the chords of `bars` (a chord a bar of 2 s), each the notes of its
    /// frequencies at 0.2 of full scale, at [`RATE`].
    fn chords(bars: &[&[f64]]) -> Vec<f32> {
        let per_bar = 2 * RATE as usize;
        let mut sound = Vec::with_capacity(per_bar * bars.len());
        for (bar, notes) in bars.iter().enumerate() {
            for at in 0..per_bar {
                let time = (bar * per_bar + at) as f64 / f64::from(RATE);
                let sample: f64 = notes
                    .iter()
                    .map(|hz| 0.2 * (std::f64::consts::TAU * hz * time).sin())
                    .sum();
                sound.push(sample as f32);
            }
        }
        sound
    }

    #[test]
    fn beats_of_one_chord_are_alike_and_beats_of_chords_of_no_common_pitch_are_not() {
        let c_major: &[f64] = &[261.63, 329.63, 392.0];
        let f_sharp_major: &[f64] = &[369.99, 466.16, 554.37];
        let bars = [
            c_major,
            c_major,
            f_sharp_major,
            f_sharp_major,
            c_major,
            c_major,
            f_sharp_major,
            f_sharp_major,
        ];
        let sound = chords(&bars);
        let music = piece(bars.len());
        let mut features = Features::new(RATE, 0.0, &music);
        for block in sound.chunks(10_000) {
            features.push(block);
        }
        let vectors = features.finish();
        assert_eq!(vectors.len(), music.beats.len());
        // The second beats of bars 0 and 4, both of C major, and of bar 2, of F sharp major.
        let (c, c_again, f_sharp) = (&vectors[1], &vectors[17], &vectors[9]);
        assert!(likeness(c, c_again) >= 0.95, "{}", likeness(c, c_again));
        assert!(likeness(c, f_sharp) < 0.8, "{}", likeness(c, f_sharp));
        // Each vector of a beat that sounds is of length 1.
        assert!((likeness(c, c) - 1.0).abs() < 1e-4);
    }

    #[test]
    fn a_beat_that_is_not_heard_has_a_vector_of_nought() {
        let music = piece(1);
        let mut features = Features::new(RATE, 0.0, &music);
        features.push(&vec![0.0; 2 * RATE as usize]);
        let vectors = features.finish();
        assert_eq!(vectors.len(), 4);
        for vector in &vectors {
            assert!(vector.iter().all(|value| value.abs() < 1e-9), "{vector:?}");
        }
    }
}

//! The sound of a clip whose sound by models is in force (video spec §15.1): its media's sound as
//! the mixer reads it ([`Reader`]), the stems that the `stems` job made of it mixed in
//! (`columbina_ai::sound::mix`), and the Dialogue Leveler's envelope after the mix.
//!
//! The stems are kept at 48 kHz in blocks of 10 s of media time (`sound::plan`). At another rate
//! of the timeline, each run of them is made that rate by `media_io::resample`, from a little
//! before the run to a little after it so that the filter has what it reaches for, and cut where
//! the run lies: both ends of what is resampled are at a sample of 48 kHz and of the timeline at
//! once (a whole number of steps of `48000 / gcd` and `rate / gcd` samples), so that its first
//! sample is a sample of the timeline.
//!
//! What is not made yet is heard as the original: a block of the stems that the series does not
//! hold, or that holds what is not of the plan's stems and channels, leaves its part of a read as
//! the media's sound, and a block of the envelope that is not held is 0 dB. An export never meets
//! one: it waited for them (`sound::plan::ensure_for_export`). The series are looked at again at
//! each read (the store finds a chunk written since by its length), so that what a job makes
//! while the timeline plays is heard from then on; the block that playback reads next, and the
//! envelope of the two seconds ahead, are read into the store's memory on its own thread.
//!
//! Nothing here runs on the thread of the mix: the readers ahead of playback
//! (`columbina_audio::play::fetcher`), the thread that builds a graph, an export's worker and an
//! analysis read through it.

use std::ops::Range;
use std::sync::Arc;

use columbina_ai::sound::mix::{apply_gain_envelope, Along, Mix, BLOCKS_A_SECOND};

use super::reader::Reader;
use crate::video_ai::media_io;
use crate::video_ai::sound::plan::{
    Plan, Process, BLOCK, ENCODING, LEVELER_CHUNK, RATE, STEMS_CHUNK,
};
use crate::video_ai::store::{Series, SeriesId, Stores};

/// How many samples at 48 kHz a run of the stems that is made the rate of the timeline reaches
/// beyond what is read on either side, at the least: more than the filter of the resampler
/// reaches (16 to 18 samples at the rates of sound, `columbina_audio::graph::clip::radius`).
const MARGIN: i64 = 64;

/// How many blocks of the envelope of the Leveler (of 100 ms) are read into the store's memory
/// ahead of the last one read: two seconds.
const LEVELER_AHEAD: i64 = 20;

/// What a feed reads a clip through: its media's reader as it is, or with the stems of its sound
/// by models mixed in.
pub(crate) enum ClipReader {
    /// The media's sound as the mixer always read it.
    Plain(Box<Reader>),
    /// The media's sound with the stems and the envelope of its plan.
    Stems(Box<StemsReader>),
}

impl ClipReader {
    /// The reader of the media's sound as it is.
    pub(crate) fn new(reader: Reader) -> ClipReader {
        ClipReader::Plain(Box::new(reader))
    }

    /// The samples of `range` (as [`Reader::read`] counts them).
    pub(crate) fn read(&mut self, range: Range<i64>) -> Result<Vec<f32>, String> {
        match self {
            ClipReader::Plain(reader) => reader.read(range),
            ClipReader::Stems(reader) => reader.read(range),
        }
    }

    /// It as `plan` says, its stems read from `stores`, at `rate`: the stems mixed in where there
    /// is a plan and a store (the hooks are attached), else the media's reader alone. A reader
    /// of stems is given the plan anew, so that a reader taken from a pool is heard by the plan
    /// of the feed that takes it, whatever the one that let it go had, and a change of the
    /// settings of a clip opens no decoder.
    pub(crate) fn planned(
        self,
        plan: Option<Plan>,
        stores: Option<&Arc<Stores>>,
        rate: u32,
    ) -> ClipReader {
        match (self, plan, stores) {
            (ClipReader::Stems(mut reader), Some(plan), Some(_)) => {
                reader.set_plan(plan);
                ClipReader::Stems(reader)
            }
            (ClipReader::Plain(reader), Some(plan), Some(stores)) => ClipReader::Stems(Box::new(
                StemsReader::new(*reader, plan, Arc::clone(stores), rate),
            )),
            (ClipReader::Stems(reader), _, _) => ClipReader::new(reader.into_original()),
            (reader @ ClipReader::Plain(_), _, _) => reader,
        }
    }

    /// The plan that it reads by, where it mixes stems in.
    #[cfg(test)]
    pub(crate) fn plan(&self) -> Option<&Plan> {
        match self {
            ClipReader::Stems(reader) => Some(&reader.plan),
            ClipReader::Plain(_) => None,
        }
    }
}

/// The series of `id` in `stores`, of chunks of `chunk`: none where there is no id, or where the
/// store refuses it (then the original is heard).
fn opened(stores: &Stores, id: Option<&SeriesId>, chunk: u32) -> Option<Series> {
    Series::open(stores, id?, chunk, ENCODING).ok()
}

/// The reader of a clip whose sound by models is in force (see the module).
pub(crate) struct StemsReader {
    /// The media's sound at the rate of the timeline, in the channels of the clip.
    original: Reader,
    plan: Plan,
    stores: Arc<Stores>,
    /// The rate of the timeline: what a read counts its samples at.
    rate: u32,
    /// The series of the stems of the plan.
    stems: Option<Series>,
    /// The series of the envelope of its Leveler.
    leveler: Option<Series>,
    /// The block of the stems mixed last: the one after it (before it, read backward) is read
    /// ahead into the store's memory.
    last: Option<i64>,
    /// The last block of the envelope asked to be read ahead.
    ahead: Option<i64>,
}

impl StemsReader {
    /// The reader of `original`, a reader at `rate` (the timeline's) of the media of a clip whose
    /// plan is `plan`, its stems and envelope read from `stores`.
    pub(crate) fn new(original: Reader, plan: Plan, stores: Arc<Stores>, rate: u32) -> Self {
        let stems = opened(&stores, plan.stems.as_ref(), STEMS_CHUNK);
        let leveler = opened(&stores, plan.leveler.as_ref(), LEVELER_CHUNK);
        StemsReader {
            original,
            plan,
            stores,
            rate,
            stems,
            leveler,
            last: None,
            ahead: None,
        }
    }

    /// Reads by `plan` from now on: the series of another plan are opened anew.
    pub(crate) fn set_plan(&mut self, plan: Plan) {
        if plan.stems != self.plan.stems {
            self.stems = opened(&self.stores, plan.stems.as_ref(), STEMS_CHUNK);
            self.last = None;
        }
        if plan.leveler != self.plan.leveler {
            self.leveler = opened(&self.stores, plan.leveler.as_ref(), LEVELER_CHUNK);
            self.ahead = None;
        }
        self.plan = plan;
    }

    /// The reader of the media's sound alone.
    pub(crate) fn into_original(self) -> Reader {
        self.original
    }

    /// The samples of `range`, as [`Reader::read`] counts them: the original, the stems mixed in
    /// where their blocks are made, and the envelope after that where it is.
    pub(crate) fn read(&mut self, range: Range<i64>) -> Result<Vec<f32>, String> {
        let original = self.original.read(range.clone())?;
        if range.start >= range.end || original.is_empty() {
            return Ok(original);
        }
        let channels = self.original.channels().max(1);
        let mut out = original.clone();
        self.mix_stems(&range, channels, &original, &mut out);
        self.level(&range, channels, &mut out);
        Ok(out)
    }

    /// The stems of `range` mixed into `out` from `original` (both `channels` channels
    /// interleaved), block by block, where their blocks are made.
    fn mix_stems(
        &mut self,
        range: &Range<i64>,
        channels: usize,
        original: &[f32],
        out: &mut [f32],
    ) {
        let Some(stems) = self.plan.process.as_ref().map(Process::stems) else {
            return;
        };
        let (mix, rate) = (self.plan.mix, self.rate);
        let Some(series) = &self.stems else {
            return;
        };
        // The samples of the timeline that a block lasts: as long as `BLOCK` at 48 kHz.
        let per_block = BLOCK * i64::from(rate) / i64::from(RATE);
        if matches!(mix, Mix::None) || per_block <= 0 {
            return;
        }
        // Before the media there is nothing of it to mix: the original is silence there.
        let (mut at, mut mixed) = (range.start.max(0), None);
        while at < range.end {
            let block = at.div_euclid(per_block);
            let end = ((block + 1) * per_block).min(range.end);
            if let Some(run) = run_of(series, block, (at, end), (stems, channels), rate) {
                let from = offset(at - range.start, channels);
                let to = offset(end - range.start, channels).min(out.len());
                let parts: Vec<&[f32]> = run.iter().map(Vec::as_slice).collect();
                mix.mix(&original[from..to], &parts, &mut out[from..to]);
                mixed = Some(block);
            }
            at = end;
        }
        if let Some(block) = mixed.filter(|block| self.last != Some(*block)) {
            // The next block that playback reads, read ahead on the store's own thread.
            let next = match self.last {
                Some(last) if last > block => block - 1,
                _ => block + 1,
            };
            if next >= 0 {
                self.stores
                    .prefetch(series.id(), STEMS_CHUNK, ENCODING, vec![next]);
            }
            self.last = Some(block);
        }
    }

    /// The envelope of the Leveler applied to `out` (`channels` channels interleaved) over
    /// `range`, where it has one.
    fn level(&mut self, range: &Range<i64>, channels: usize, out: &mut [f32]) {
        let rate = i64::from(self.rate);
        let Some(series) = &self.leveler else {
            return;
        };
        if rate == 0 {
            return;
        }
        // The blocks of 100 ms that the run lies in, and one more on either side, toward whose
        // centres its first and last frames go; none before the media's, whose first block's
        // gain holds before its centre.
        let first = ((range.start * BLOCKS_A_SECOND).div_euclid(rate) - 1).max(0);
        let last = ((range.end - 1) * BLOCKS_A_SECOND).div_euclid(rate) + 1;
        if last < first {
            return;
        }
        let mut found = false;
        let gains: Vec<f32> = (first..=last)
            .map(|block| {
                let gain = gain_at(series, block);
                found |= gain.is_some();
                gain.unwrap_or(0.0)
            })
            .collect();
        // The envelope ahead of playback, read into the store's memory: again where the run has
        // come near the end of what was asked, or lies elsewhere (a jump).
        let asked = self.ahead.unwrap_or(i64::MIN);
        if last >= 0 && (last + LEVELER_AHEAD / 2 > asked || last + 2 * LEVELER_AHEAD < asked) {
            let items: Vec<i64> = (last + 1..=last + LEVELER_AHEAD).collect();
            self.stores
                .prefetch(series.id(), LEVELER_CHUNK, ENCODING, items);
            self.ahead = Some(last + LEVELER_AHEAD);
        }
        if found {
            let along = Along {
                channels,
                first: range.start,
                block: first,
            };
            apply_gain_envelope(out, &gains, self.rate, along);
        }
    }
}

/// The place in an interleaved run of `frames` frames of `channels` channels.
fn offset(frames: i64, channels: usize) -> usize {
    usize::try_from(frames).unwrap_or(0) * channels
}

/// The gain in dB of block `block` of the envelope `series`, where it holds it.
fn gain_at(series: &Series, block: i64) -> Option<f32> {
    if block < 0 {
        return None;
    }
    let bytes = series.get(block).ok().flatten()?;
    let word = <[u8; 4]>::try_from(bytes.get(..4)?).ok()?;
    Some(f32::from_le_bytes(word))
}

/// The greatest number that divides both.
fn gcd(a: u32, b: u32) -> u32 {
    if b == 0 {
        a
    } else {
        gcd(b, a % b)
    }
}

/// The samples of a step at 48 kHz and at `rate` that last as long as each other, as few as
/// there are: a run of a whole number of steps from a whole step begins at a sample of each.
fn steps(rate: u32) -> (i64, i64) {
    let common = gcd(RATE, rate).max(1);
    (i64::from(RATE / common), i64::from(rate / common))
}

/// Per stem, the samples of frames `from` to the one before `to` of the timeline (at `rate`),
/// interleaved over `channels`, of block `block` of `series`: made the timeline's rate where it
/// is not 48 kHz, from a little before to a little after (see the module). None where the series
/// does not hold that block, or holds what is not of `stems` stems of `channels` channels.
fn run_of(
    series: &Series,
    block: i64,
    (from, to): (i64, i64),
    (stems, channels): (usize, usize),
    rate: u32,
) -> Option<Vec<Vec<f32>>> {
    if block < 0 || !series.has(block) {
        return None;
    }
    if rate == RATE {
        return gather(series, block, (from, to), (stems, channels));
    }
    let (step, beat) = steps(rate);
    let margin = MARGIN / step + 1;
    let first = from.div_euclid(beat) - margin;
    let last = (to - 1).div_euclid(beat) + 1 + margin;
    let run = gather(
        series,
        block,
        (first * step, last * step),
        (stems, channels),
    )?;
    let start = first * beat;
    let (cut_from, cut_to) = (offset(from - start, channels), offset(to - start, channels));
    let count = u16::try_from(channels).ok()?;
    run.iter()
        .map(|samples| {
            let made = media_io::resample(samples, count, RATE, rate);
            made.get(cut_from..cut_to).map(<[f32]>::to_vec)
        })
        .collect()
}

/// Per stem, the samples at 48 kHz of frames `from` to the one before `to` of the media,
/// interleaved over `channels`: silence where no block holds them (before the media, after its
/// end, or in a block not made). None where block `need` is not held, or not of `stems` stems of
/// `channels` channels.
fn gather(
    series: &Series,
    need: i64,
    (from, to): (i64, i64),
    (stems, channels): (usize, usize),
) -> Option<Vec<Vec<f32>>> {
    let length = usize::try_from(to - from).ok()?;
    let mut run = vec![vec![0.0_f32; length * channels]; stems];
    let mut found = false;
    let mut block = from.div_euclid(BLOCK);
    while block * BLOCK < to {
        let held = if block >= 0 {
            series.get(block).ok().flatten()
        } else {
            None
        };
        match held.and_then(|bytes| Block::of(bytes, stems, channels)) {
            Some(held) => {
                found |= block == need;
                let begins = block * BLOCK;
                let held_frames = i64::try_from(held.frames).ok()?;
                let (start, end) = (from.max(begins), to.min(begins + held_frames));
                for frame in start..end {
                    let within = usize::try_from(frame - begins).ok()?;
                    let into = offset(frame - from, channels);
                    for (stem, samples) in run.iter_mut().enumerate() {
                        let samples = &mut samples[into..into + channels];
                        for (channel, sample) in samples.iter_mut().enumerate() {
                            *sample = held.sample(stem, within, channel);
                        }
                    }
                }
            }
            None if block == need => return None,
            None => {}
        }
        block += 1;
    }
    found.then_some(run)
}

/// A block of the stems as a series holds it (`sound::plan`): per stem, `frames` frames of
/// `channels` channels, each sample an `f32` LE.
struct Block {
    bytes: Arc<Vec<u8>>,
    channels: usize,
    frames: usize,
}

impl Block {
    /// The block of `bytes`, of `stems` stems of `channels` channels; none where they are not a
    /// whole number of frames of that.
    fn of(bytes: Arc<Vec<u8>>, stems: usize, channels: usize) -> Option<Block> {
        let size = stems.checked_mul(channels)?.checked_mul(4)?;
        if size == 0 || !bytes.len().is_multiple_of(size) {
            return None;
        }
        let frames = bytes.len() / size;
        Some(Block {
            bytes,
            channels,
            frames,
        })
    }

    /// Channel `channel` of frame `frame` of stem `stem`.
    fn sample(&self, stem: usize, frame: usize, channel: usize) -> f32 {
        let at = ((stem * self.frames + frame) * self.channels + channel) * 4;
        self.bytes
            .get(at..at + 4)
            .and_then(|word| <[u8; 4]>::try_from(word).ok())
            .map_or(0.0, f32::from_le_bytes)
    }
}

#[cfg(test)]
#[path = "stems_tests.rs"]
mod tests;

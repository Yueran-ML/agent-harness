//! Speaker Detection (video spec §12.2, requirement V1.2) and the editing of transcripts (§12.3,
//! V1.3).
//!
//! The voices of a project are remembered across its media (p. 852): every speaker found is kept
//! in the project's speakers (`ai.speakers`, shown as "Speaker 1", "Speaker 2" until named, and
//! named once for all), and the print of its voice in the project's voice prints (`ai.voices`, an
//! analysis of the pixel store, §5.2), so that media transcribed later is given the speakers
//! already heard where a voice is theirs.
//!
//! [`assign`] gives the words of a transcript their speakers: prints of CAM++ of windows of 1.5 s,
//! every 0.75 s, within the speech that the media's VAD series holds (made by
//! `transcribe::vad_of` where it is not yet), clustered by their cosine (average link, at
//! `SAME_SPEAKER` or into as many speakers as asked); each cluster given the speaker of the
//! project whose voice is nearest where it is near enough, else a new speaker whose id is made of
//! its print (`sp-` and 8 hexadecimal digits, D7); each word the speaker of the windows over its
//! middle; and the voices of the project moved by what was heard of them, each by as many windows
//! as it was made of. The job `speakers` does that for the media asked, or takes every speaker
//! away (`reset`); either commits as one step. `transcript.edit` applies the changes of the
//! Transcription window to a media's transcript (`Transcript::changed`) as one step of the one
//! who asked.
//!
//! The part that reads the sound and runs CAM++ is given the sound through `Sounding` and the job
//! through `Printing`, and CAM++ as a `Run` closure, so that the tests give fakes of each and never
//! a model's file.

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use clavilux_ai::cluster;
use clavilux_infer::audio::fbank;
use clavilux_infer::models::speech::{campplus, silero};
use clavilux_infer::models::Run;
use clavilux_infer::{InferError, Input, Runtime};
use clavilux_model::transcript::{
    Speaker, Transcript, TranscriptChange, TranscriptRef, Voice, VoicePrints, Word,
};
use clavilux_model::{Id, Media, OpError, Project};
use clavilux_pixels::{Digest, Store};
use serde::Deserialize;
use serde_json::value::RawValue;
use serde_json::{json, Value};

use crate::photo::jobs::{JobFailure, JobOutcome};
use crate::rpc::{self, Fault};
use crate::session::{Connection, Engine, Kind, Reply};
use crate::video_ai::jobs::{Lane, Progress, VideoJobContext};
use crate::video_ai::media_io::Sound;
use crate::video_ai::speech::transcribe::vad_of;
use crate::video_ai::store::{analyses, Series, SeriesId};
use crate::video_ai::VideoParts;

/// The model whose prints tell voices apart (§8.2): CAM++ of 3D-Speaker, run on the processor.
const MODEL: &str = "campplus_zh_en";

/// Its graph.
const FILE: &str = "campplus_zh_en_16k.onnx";

/// What the voice prints of a project say they were made by, their version and their kind
/// (§5.2).
const PRINTS_MODEL: &str = "campplus_zh_en/1";
const PRINTS_VERSION: u32 = 1;
const PRINTS_KIND: &str = "voices";

/// The rate of the sound that prints are taken of: the VAD's (§12.1).
const RATE: u32 = 16_000;

/// The samples of an item of the VAD series: 32 ms (§6.3).
const BLOCK: usize = silero::CHUNK;

/// A window whose print is taken: 1.5 s of speech (§12.2).
const WINDOW: usize = 24_000;

/// [`WINDOW`] in microseconds.
const WINDOW_US: i64 = 1_500_000;

/// From one window to the next: 0.75 s (§12.2).
const STEP: usize = 12_000;

/// The shortest speech whose print is taken: 0.4 s, a guess (a print of less is more of the room
/// than of the voice). The words of shorter speech take the speaker of the nearest window.
const SHORTEST: usize = 6_400;

/// The most sound read at once for prints: 30 s, so that a long run of speech is not held whole.
const READ_MOST: usize = 480_000;

/// The bins of the filter bank that CAM++ takes (§8.4).
const BINS: usize = 80;

/// The cosine at and above which two voices are one speaker's (§12.2): a guess.
const SAME_SPEAKER: f32 = 0.6;

/// The most prints that are clustered together, an hour of speech: the clustering holds the
/// cosine of every two (46 MB for these). Of more, every so many are clustered, and each of the
/// others is given the cluster whose centroid is nearest it.
const MOST_CLUSTERED: usize = 4_800;

/// How far a word that no window is over may be from the nearest window, to be given its
/// speaker: 1 s, a guess.
const REACH_US: i64 = 1_000_000;

/// What the VAD tells speech from the rest at: the defaults of §8.4, as transcription takes them.
const SPEECH_FOUND: silero::VadOptions = silero::VadOptions {
    threshold: 0.5,
    negative: 0.35,
    min_speech_ms: 250,
    min_silence_ms: 100,
    pad_ms: 30,
};

/// The stage of the progress in which the prints of the speech are taken.
const SPEAKERS: &str = "speakers";

/// The stage in which the transcripts given speakers are written.
const WRITING: &str = "writing";

/// Speakers given to the words of a transcript (§12.2).
#[derive(Clone, Debug, PartialEq)]
pub struct Assigned {
    /// The transcript, each of its words of the speaker heard over it, or of none.
    pub transcript: Transcript,
    /// The speakers of the project, the new ones after those it had, in the order found.
    pub speakers: Vec<Speaker>,
    /// The voice prints of the project: of each of its speakers that has a voice, the voices
    /// heard moved toward what was heard of them, the new ones after the others.
    pub voices: VoicePrints,
}

/// Speakers given to the words of `transcript`, of `media` (§12.2): prints of CAM++ of windows
/// of 1.5 s every 0.75 s within the speech of the media's VAD series (made where items are
/// missing), L2-normalised; clustered at the cosine `SAME_SPEAKER`, or into `count` speakers;
/// each cluster given the speaker of `speakers` whose voice of `voices` is nearest where the
/// cosine is at least `SAME_SPEAKER`, else a new speaker (`sp-` and 8 hexadecimal digits of the
/// SHA-256 of its centroid's bytes, of no name); each word the speaker of the windows over its
/// middle (the one whose middle is nearest it), or of the nearest window within 1 s, and a
/// silence none; the voices moved, each by the windows of what was heard of it. Voices of no
/// speaker of `speakers`, or of another model or version, are not heard.
///
/// # Errors
/// CAM++ is not installed, or fails (`model`, its id in `result`); the job is cancelled
/// (`cancelled`); the speech of the media cannot be found (what `vad_of` fails with) or its sound
/// read (`failed`).
pub fn assign(
    context: &mut VideoJobContext<'_>,
    media: &Media,
    transcript: &Transcript,
    speakers: &[Speaker],
    voices: Option<&VoicePrints>,
    count: Option<usize>,
) -> Result<Assigned, JobFailure> {
    let parts = Arc::clone(&context.parts);
    require(&parts.ai)?;
    let vad = vad_of(context, media)?;
    let mut sound = Sound::speech(media, RATE).map_err(|fault| unheard(&media.id, &fault))?;
    let samples = samples_in(sound.duration_us());
    let probabilities = probabilities_of(&vad, samples.div_ceil(BLOCK), &media.id)?;
    let segments = silero::segments(&probabilities, &SPEECH_FOUND, samples);
    let cancel = context.cancel.clone();
    let run = |inputs: Vec<Input>| parts.ai.run(MODEL, FILE, inputs, &cancel);
    let taken = printed(context, &mut sound, &media.id, &segments, &run)?;
    Ok(assigned(transcript, &taken, speakers, voices, count))
}

/// The probability of speech of each of the first `blocks` blocks that `series` (the VAD series of
/// media `media`) holds: none held is no speech.
///
/// # Errors
/// The series cannot be read (`failed`).
fn probabilities_of(series: &Series, blocks: usize, media: &str) -> Result<Vec<f32>, JobFailure> {
    (0..blocks)
        .map(|block| {
            let held = series.get(item_of(block)).map_err(|error| {
                failed(format!(
                    "the speech of media {media} cannot be read: {error}"
                ))
            })?;
            Ok(held
                .and_then(|bytes| bytes.first().copied())
                .map_or(0.0, |byte| f32::from(byte) / 255.0))
        })
        .collect()
}

/// The sound that prints are taken of: 16 kHz mono, in media time. A media's `Sound` is one; the
/// tests give a fake.
trait Sounding {
    /// Its samples from `from_us` to `to_us`, silence beyond the media.
    fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, Fault>;
}

impl Sounding for Sound {
    fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, Fault> {
        self.read(from_us, to_us)
    }
}

/// What prints are taken within: whether to stop, and where how far they have come is told. A
/// job's context is one; the tests give a fake.
trait Printing {
    /// Whether the job was cancelled.
    fn stopped(&self) -> bool;
    /// Tell the share of the windows printed.
    fn told(&mut self, share: f64);
}

impl Printing for VideoJobContext<'_> {
    fn stopped(&self) -> bool {
        self.cancel.is_cancelled()
    }

    fn told(&mut self, share: f64) {
        tell(self, SPEAKERS, share);
    }
}

/// A window of speech whose print is taken: its samples at 16 kHz from the media's origin,
/// `start..end`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Window {
    start: usize,
    end: usize,
}

impl Window {
    fn start_us(self) -> i64 {
        us_of(self.start)
    }

    fn end_us(self) -> i64 {
        us_of(self.end)
    }

    fn centre_us(self) -> i64 {
        us_of(self.start + (self.end - self.start) / 2)
    }
}

/// The windows of the speech `segment` (samples at 16 kHz): of 1.5 s, every 0.75 s from its
/// start, the last ending at its end; the whole of it where it is no longer; none where it is
/// shorter than `SHORTEST`.
fn windows_in(segment: &Range<usize>) -> Vec<Window> {
    let length = segment.end.saturating_sub(segment.start);
    if length < SHORTEST {
        return Vec::new();
    }
    if length <= WINDOW {
        return vec![Window {
            start: segment.start,
            end: segment.end,
        }];
    }
    let mut windows = Vec::new();
    let mut start = segment.start;
    while start + WINDOW < segment.end {
        windows.push(Window {
            start,
            end: start + WINDOW,
        });
        start += STEP;
    }
    windows.push(Window {
        start: segment.end - WINDOW,
        end: segment.end,
    });
    windows
}

/// The windows of `windows` (in order) that are read together, as places among them: each run of
/// windows of at most `READ_MOST` samples from the start of its first to the end of its last.
fn read_together(windows: &[Window]) -> Vec<Range<usize>> {
    let mut runs = Vec::new();
    let mut first = 0;
    while first < windows.len() {
        let start = windows[first].start;
        let mut after = first + 1;
        while after < windows.len() && windows[after].end - start <= READ_MOST {
            after += 1;
        }
        runs.push(first..after);
        first = after;
    }
    runs
}

/// The windows of speech of a media and their prints, in their order.
struct Printed {
    windows: Vec<Window>,
    prints: Vec<Vec<f32>>,
}

/// The prints of the windows of `segments` of the sound of media `media` (`sound`, at 16 kHz):
/// Kaldi's filter bank of each, and CAM++ of it (`run`), the sound read a run of windows at a
/// time (`read_together`).
///
/// # Errors
/// The job is cancelled (`cancelled`); the sound cannot be read (`failed`); CAM++ fails
/// (`model`).
fn printed(
    work: &mut dyn Printing,
    sound: &mut dyn Sounding,
    media: &str,
    segments: &[Range<usize>],
    run: Run<'_>,
) -> Result<Printed, JobFailure> {
    let planned: Vec<Vec<Window>> = segments.iter().map(windows_in).collect();
    let total = planned.iter().map(Vec::len).sum::<usize>();
    let mut taken = Printed {
        windows: Vec::with_capacity(total),
        prints: Vec::with_capacity(total),
    };
    let mut done = 0;
    for windows in &planned {
        for together in read_together(windows) {
            let first = windows[together.start].start;
            let end = windows[together.end - 1].end;
            let samples = sound
                .samples(us_of(first), us_of(end))
                .map_err(|fault| unheard(media, &fault))?;
            for window in &windows[together] {
                if work.stopped() {
                    return Err(cancelled());
                }
                done += 1;
                let from = (window.start - first).min(samples.len());
                let to = (window.end - first).min(samples.len());
                let (features, frames) = fbank::kaldi(&samples[from..to], BINS);
                if frames > 0 {
                    let print = campplus::embedding(&features, frames, run)
                        .map_err(|error| model_failure(&error))?;
                    taken.windows.push(*window);
                    taken.prints.push(print);
                }
                work.told(share(done, total));
            }
        }
    }
    Ok(taken)
}

/// The windows of a cluster of prints and their centroid (L2-normalised).
struct Cluster {
    centroid: Vec<f32>,
    windows: Vec<usize>,
}

/// The clusters of `prints` (`clavilux_ai::cluster::agglomerate` at `SAME_SPEAKER`, or into
/// `count`), in the order of their first window.
fn clusters_of(prints: &[Vec<f32>], count: Option<usize>) -> Vec<Cluster> {
    clusters_within(prints, count, MOST_CLUSTERED)
}

/// [`clusters_of`], of at most `most` prints clustered together: of more, every so many (the
/// first among them) are clustered, and each of the others is given the cluster whose centroid
/// is nearest it.
fn clusters_within(prints: &[Vec<f32>], count: Option<usize>, most: usize) -> Vec<Cluster> {
    if prints.is_empty() {
        return Vec::new();
    }
    let every = prints.len().div_ceil(most.max(1));
    let labels = if every <= 1 {
        cluster::agglomerate(prints, SAME_SPEAKER, count)
    } else {
        let sampled: Vec<Vec<f32>> = prints.iter().step_by(every).cloned().collect();
        let found = cluster::agglomerate(&sampled, SAME_SPEAKER, count);
        let centroids = centroids_of(&sampled, &found);
        prints
            .iter()
            .enumerate()
            .map(|(at, print)| {
                if at % every == 0 {
                    found[at / every]
                } else {
                    nearest_centroid(&centroids, print)
                }
            })
            .collect()
    };
    let mut clusters: Vec<Cluster> = members_of(&labels)
        .into_iter()
        .filter(|windows| !windows.is_empty())
        .map(|windows| {
            let held: Vec<&[f32]> = windows
                .iter()
                .map(|&window| prints[window].as_slice())
                .collect();
            Cluster {
                centroid: cluster::centroid(&held),
                windows,
            }
        })
        .collect();
    clusters.sort_by_key(|cluster| cluster.windows[0]);
    clusters
}

/// The places of the members of each cluster of `labels` (a cluster number for each place), by
/// cluster number.
fn members_of(labels: &[usize]) -> Vec<Vec<usize>> {
    let mut members: Vec<Vec<usize>> = Vec::new();
    for (at, &label) in labels.iter().enumerate() {
        if members.len() <= label {
            members.resize_with(label + 1, Vec::new);
        }
        members[label].push(at);
    }
    members
}

/// The centroid of each cluster of `labels` over `prints`, by cluster number.
fn centroids_of(prints: &[Vec<f32>], labels: &[usize]) -> Vec<Vec<f32>> {
    members_of(labels)
        .iter()
        .map(|members| {
            let held: Vec<&[f32]> = members.iter().map(|&at| prints[at].as_slice()).collect();
            cluster::centroid(&held)
        })
        .collect()
}

/// The number of the centroid of `centroids` nearest `print` by their cosine (the first of two as
/// near).
fn nearest_centroid(centroids: &[Vec<f32>], print: &[f32]) -> usize {
    let mut best: Option<(usize, f32)> = None;
    for (at, centroid) in centroids.iter().enumerate() {
        let cosine = cluster::cosine(centroid, print);
        if best.is_none_or(|(_, most)| cosine > most) {
            best = Some((at, cosine));
        }
    }
    best.map_or(0, |(at, _)| at)
}

/// What each voice heard again is moved by: the centroid of each cluster of it, and its windows.
type Moves = Vec<(Vec<f32>, u32)>;

/// The speakers of `transcript` of what its sound printed (see [`assign`]).
fn assigned(
    transcript: &Transcript,
    printed: &Printed,
    speakers: &[Speaker],
    voices: Option<&VoicePrints>,
    count: Option<usize>,
) -> Assigned {
    let known = known_voices(speakers, voices);
    let mut list = speakers.to_vec();
    let mut heard = known.clone();
    let mut moves: Vec<Moves> = vec![Vec::new(); known.len()];
    let mut of_window: Vec<Option<Id>> = vec![None; printed.windows.len()];
    let clusters = clusters_of(&printed.prints, count);
    let mut matches: Vec<_> = clusters
        .iter()
        .map(|c| nearest(&known, &c.centroid))
        .collect();
    if count.is_some() {
        // A requested count denotes distinct speakers. For each known voice,
        // reserve its name for the closest cluster and keep the others distinct.
        for (voice, prior) in known.iter().enumerate() {
            let best = matches
                .iter()
                .enumerate()
                .filter(|(_, m)| **m == Some(voice))
                .map(|(i, _)| (i, cluster::cosine(&prior.centroid, &clusters[i].centroid)))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i);
            for (i, matched) in matches.iter_mut().enumerate() {
                if *matched == Some(voice) && Some(i) != best {
                    *matched = None;
                }
            }
        }
    }
    for (cluster, matched) in clusters.into_iter().zip(matches) {
        let windows = u32::try_from(cluster.windows.len()).unwrap_or(u32::MAX);
        let speaker = if let Some(at) = matched {
            moves[at].push((cluster.centroid.clone(), windows));
            known[at].speaker.clone()
        } else {
            let id = new_id(&cluster.centroid, &list);
            list.push(Speaker {
                id: id.clone(),
                name: String::new(),
            });
            heard.push(Voice {
                speaker: id.clone(),
                centroid: cluster.centroid.clone(),
                count: windows,
            });
            id
        };
        for &window in &cluster.windows {
            if let Some(held) = of_window.get_mut(window) {
                *held = Some(speaker.clone());
            }
        }
    }
    for (voice, moved) in heard.iter_mut().zip(&moves) {
        if !moved.is_empty() {
            *voice = moved_voice(voice, moved);
        }
    }
    let mut made = transcript.clone();
    for word in &mut made.words {
        word.speaker = speaker_at(&printed.windows, &of_window, word);
    }
    Assigned {
        transcript: made,
        speakers: list,
        voices: VoicePrints {
            version: PRINTS_VERSION,
            kind: PRINTS_KIND.to_owned(),
            model: PRINTS_MODEL.to_owned(),
            voices: heard,
        },
    }
}

/// The voices of `voices` that are heard again: of a speaker of `speakers`, in prints of the model
/// and version that this engine makes.
fn known_voices(speakers: &[Speaker], voices: Option<&VoicePrints>) -> Vec<Voice> {
    let Some(prints) = voices.filter(|prints| is_ours(prints)) else {
        return Vec::new();
    };
    prints
        .voices
        .iter()
        .filter(|voice| speakers.iter().any(|speaker| speaker.id == voice.speaker))
        .cloned()
        .collect()
}

/// Whether `prints` are voice prints of the model and version that this engine makes.
fn is_ours(prints: &VoicePrints) -> bool {
    prints.version == PRINTS_VERSION && prints.kind == PRINTS_KIND && prints.model == PRINTS_MODEL
}

/// The place in `voices` of the one nearest `centroid` by their cosine, where that is at least
/// `SAME_SPEAKER` (the first of two as near); none where none is, or none is of its length.
fn nearest(voices: &[Voice], centroid: &[f32]) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (at, voice) in voices.iter().enumerate() {
        if voice.centroid.len() != centroid.len() {
            continue;
        }
        let cosine = cluster::cosine(&voice.centroid, centroid);
        if cosine >= SAME_SPEAKER && best.is_none_or(|(_, most)| cosine > most) {
            best = Some((at, cosine));
        }
    }
    best.map(|(at, _)| at)
}

/// The id of a new speaker whose voice is `centroid` (D7): `sp-` and the first 8 hexadecimal
/// digits of the SHA-256 of the centroid's bytes (little-endian floats), or the next 8 where
/// those are held by one of `speakers`.
fn new_id(centroid: &[f32], speakers: &[Speaker]) -> Id {
    let bytes: Vec<u8> = centroid
        .iter()
        .flat_map(|value| value.to_le_bytes())
        .collect();
    let hex = Digest::of(&bytes).hex();
    let taken = |id: &str| speakers.iter().any(|speaker| speaker.id == id);
    for at in (0..hex.len()).step_by(8) {
        let id = format!("sp-{}", &hex[at..at + 8]);
        if !taken(&id) {
            return id;
        }
    }
    let mut more = 2_u32;
    loop {
        let id = format!("sp-{}-{more}", &hex[..8]);
        if !taken(&id) {
            return id;
        }
        more = more.saturating_add(1);
    }
}

/// `voice` moved by what was heard of it again (`moved`): the centroid of its windows and of
/// theirs, each by its count (L2-normalised), and the count of them all.
#[allow(
    clippy::cast_possible_truncation,
    reason = "a centroid of unit length, made floats of 32 bits again as prints are"
)]
fn moved_voice(voice: &Voice, moved: &[(Vec<f32>, u32)]) -> Voice {
    let mut sum: Vec<f64> = voice
        .centroid
        .iter()
        .map(|value| f64::from(*value) * f64::from(voice.count))
        .collect();
    let mut count = voice.count;
    for (centroid, windows) in moved {
        for (held, value) in sum.iter_mut().zip(centroid) {
            *held += f64::from(*value) * f64::from(*windows);
        }
        count = count.saturating_add(*windows);
    }
    let length = sum.iter().map(|value| value * value).sum::<f64>().sqrt();
    let centroid = if length > 0.0 {
        sum.iter().map(|value| (value / length) as f32).collect()
    } else {
        voice.centroid.clone()
    };
    Voice {
        speaker: voice.speaker.clone(),
        centroid,
        count,
    }
}

/// The speaker of `word`: of the window over its middle whose own middle is nearest it, else of
/// the nearest window within `REACH_US`; none for a silence, or where no window is near.
/// `speakers` gives the speaker of each window.
fn speaker_at(windows: &[Window], speakers: &[Option<Id>], word: &Word) -> Option<Id> {
    if word.silence {
        return None;
    }
    let middle = word.start_us + (word.end_us - word.start_us) / 2;
    let after = windows.partition_point(|window| window.start_us() <= middle);
    let over = (0..after)
        .rev()
        .take_while(|&at| middle - windows[at].start_us() < WINDOW_US)
        .filter(|&at| middle < windows[at].end_us() && speakers[at].is_some())
        .min_by_key(|&at| (windows[at].centre_us() - middle).abs());
    let at = over.or_else(|| nearest_window(windows, speakers, after, middle))?;
    speakers[at].clone()
}

/// The place of the window nearest `middle` within `REACH_US` that has a speaker, of the last
/// that starts at or before it and the first that starts after it (`after`).
fn nearest_window(
    windows: &[Window],
    speakers: &[Option<Id>],
    after: usize,
    middle: i64,
) -> Option<usize> {
    let before = after
        .checked_sub(1)
        .map(|at| (at, middle - windows[at].end_us()));
    let later = windows
        .get(after)
        .map(|window| (after, window.start_us() - middle));
    [before, later]
        .into_iter()
        .flatten()
        .filter(|&(at, gap)| gap <= REACH_US && speakers[at].is_some())
        .min_by_key(|&(_, gap)| gap)
        .map(|(at, _)| at)
}

/// The samples of 16 kHz that `duration_us` microseconds of media time hold.
fn samples_in(duration_us: i64) -> usize {
    usize::try_from(duration_us.max(0).saturating_mul(2) / 125).unwrap_or(0)
}

/// The media time of sample `sample` of 16 kHz, in microseconds (62.5 a sample).
fn us_of(sample: usize) -> i64 {
    i64::try_from(sample)
        .unwrap_or(i64::MAX)
        .saturating_mul(125)
        / 2
}

/// The item of the VAD series of block `block`.
fn item_of(block: usize) -> i64 {
    i64::try_from(block).unwrap_or(i64::MAX)
}

/// The share `done` of `total` is.
#[allow(
    clippy::cast_precision_loss,
    reason = "counts of windows, far below 2^52"
)]
fn share(done: usize, total: usize) -> f64 {
    done as f64 / total.max(1) as f64
}

/// Tell how far the job has come.
fn tell(context: &mut VideoJobContext<'_>, stage: &'static str, share: f64) {
    (context.progress)(Progress {
        stage,
        share,
        done: None,
        eta: None,
    });
}

/// The fields of a job `speakers` (§7.2), its `kind` aside.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Asked {
    /// The media whose speakers are told; none for every media that has a transcript of its
    /// file and sound.
    #[serde(default)]
    media: Option<Vec<Id>>,
    /// The speakers that each media is told apart into; none for as many as are heard.
    #[serde(default)]
    count: Option<usize>,
    /// Every speaker taken away instead (Reset Speaker Data, p. 850).
    #[serde(default)]
    reset: bool,
}

impl Asked {
    /// The fields of `params` (its `kind` aside).
    ///
    /// # Errors
    /// They name a field that the job does not take or are not of their kinds, give `reset` with
    /// `media` or `count`, ask for no speaker, or name no media (`job_fields`).
    fn of(params: &Value) -> Result<Asked, JobFailure> {
        let mut fields = params.as_object().cloned().unwrap_or_default();
        fields.remove("kind");
        let asked: Asked = serde_json::from_value(Value::Object(fields)).map_err(|error| {
            job_fields(&format!(
                "a speakers job takes media?, count? and reset?: {error}"
            ))
        })?;
        if asked.reset && (asked.media.is_some() || asked.count.is_some()) {
            return Err(job_fields(
                "a speakers job with reset takes every speaker away, of every media: it takes no \
                 media and no count",
            ));
        }
        if asked.count == Some(0) {
            return Err(job_fields(
                "a speakers job is asked for no speaker: count is at least 1",
            ));
        }
        if asked.media.as_ref().is_some_and(Vec::is_empty) {
            return Err(job_fields(
                "a speakers job is asked of no media: media names one at least, or is left out",
            ));
        }
        Ok(asked)
    }
}

/// Run the job `speakers` (§12.2): `reset` takes every speaker away from the words of every
/// transcript and from the project (its speakers and its voices), one step; else the speakers of
/// each media asked are given by [`assign`], the voices heard in one going on to the next, and
/// committed with the project's speakers and voices, one step. The result is `{speakers: [{id,
/// name}]}`: the speakers heard, in the order of the project's (none for `reset`).
///
/// # Errors
/// The fields are not the job's (`job_fields`); CAM++ is not installed (`model`); a media asked
/// is not in the project (`no_media`), or has no transcript of its file (`no_transcript`), or no
/// media has where none is asked; no speech is heard over the words of any (`no_speech`); and as
/// [`assign`].
pub fn run(context: &mut VideoJobContext<'_>, params: &Value) -> Result<JobOutcome, JobFailure> {
    let asked = Asked::of(params)?;
    let parts = Arc::clone(&context.parts);
    let project = parts.state.blocking_lock().snapshot();
    if asked.reset {
        return reset_all(&parts.pixels, &project);
    }
    require(&parts.ai)?;
    let chosen = chosen(&project, asked.media.as_deref())?;
    detect(context, &parts.pixels, &project, &chosen, asked.count)
}

/// The lane of the job `speakers`: the processor's, where CAM++ runs (§8.2).
#[must_use]
pub fn lane(_parts: &VideoParts, _params: &Value) -> Lane {
    Lane::Cpu
}

/// The series that a job `speakers` makes: none of its own (the VAD series that it reads is
/// made by transcription's `vad_of`, whose series it is).
///
/// # Errors
/// Never: the signature of every kind's (§7.9).
#[allow(
    clippy::unnecessary_wraps,
    reason = "the signature of every kind's series_ids (video spec §7.9): this kind makes none"
)]
pub fn series_ids(
    _parts: &VideoParts,
    _project: &Project,
    _params: &Value,
) -> Result<Vec<(Id, SeriesId)>, Fault> {
    Ok(Vec::new())
}

/// A media whose speakers a job tells, and the reference of its transcript as the job read it.
struct Chosen<'p> {
    media: &'p Media,
    read: TranscriptRef,
}

/// The media of `project` that a job asks the speakers of, each once: those of `asked`, or every
/// media that has a transcript of its file and sound where none is asked (a transcript of
/// another file is of words that its sound does not say).
///
/// # Errors
/// A media asked is not in the project (`no_media`), or has no transcript, or one of another file
/// (`no_transcript`); no media has a transcript of its file and sound where none is asked
/// (`no_transcript`).
fn chosen<'p>(project: &'p Project, asked: Option<&[Id]>) -> Result<Vec<Chosen<'p>>, JobFailure> {
    let Some(asked) = asked else {
        let every: Vec<Chosen<'p>> = project
            .media
            .iter()
            .filter_map(|media| {
                let read = media.ai.transcript.clone()?;
                let heard = read.of == media.identity.digest && media.facts.audio.is_some();
                heard.then_some(Chosen { media, read })
            })
            .collect();
        if every.is_empty() {
            return Err(JobFailure::new(
                "no_transcript",
                "no media of the project has a transcript of its file and sound",
            ));
        }
        return Ok(every);
    };
    let mut chosen: Vec<Chosen<'p>> = Vec::with_capacity(asked.len());
    for id in asked {
        if chosen.iter().any(|held| held.media.id == *id) {
            continue;
        }
        let media = project
            .media
            .iter()
            .find(|media| media.id == *id)
            .ok_or_else(|| {
                JobFailure::new("no_media", format!("there is no media {id} in the project"))
            })?;
        let read = media.ai.transcript.clone().ok_or_else(|| {
            JobFailure::new("no_transcript", format!("the media {id} has no transcript"))
        })?;
        if read.of != media.identity.digest {
            return Err(JobFailure::new(
                "no_transcript",
                format!(
                    "the transcript of media {id} is of another file than the media is now: it is \
                     transcribed again first"
                ),
            ));
        }
        chosen.push(Chosen { media, read });
    }
    Ok(chosen)
}

fn retain_speakers(
    pixels: &Store,
    project: &Project,
    chosen: &[Chosen<'_>],
    made: &[Transcript],
    speakers: &mut Vec<Speaker>,
    voices: Option<&mut VoicePrints>,
) -> Read {
    // Unreadable transcripts may still reference a speaker. Keep the roster in that case.
    let mut used: BTreeSet<Id> = made
        .iter()
        .flat_map(|text| &text.words)
        .filter_map(|word| word.speaker.clone())
        .collect();
    let mut read_all = Vec::new();
    let complete = project.media.iter().all(|media| {
        if chosen.iter().any(|each| media.id == each.media.id) {
            return true;
        }
        let Some(reference) = media.ai.transcript.as_ref() else {
            return true;
        };
        read_all.push((media.id.clone(), reference.clone()));
        let Ok(text) = transcript_at(pixels, &reference.digest) else {
            return false;
        };
        used.extend(text.words.iter().filter_map(|word| word.speaker.clone()));
        true
    });
    if complete {
        speakers.retain(|speaker| !speaker.name.is_empty() || used.contains(&speaker.id));
        if let Some(prints) = voices {
            prints
                .voices
                .retain(|voice| speakers.iter().any(|s| s.id == voice.speaker));
        }
    }
    read_all
}

/// The speakers of `chosen` given by [`assign`], one media after another, and what commits them:
/// `set_project_ai {speakers, voices}` where they changed, then `set_media_ai {transcript}` of
/// each media whose transcript changed, one step, applied only where the project's speakers and
/// voices and each transcript are as the job read them.
///
/// # Errors
/// As [`run`].
fn detect(
    context: &mut VideoJobContext<'_>,
    pixels: &Store,
    project: &Project,
    chosen: &[Chosen<'_>],
    count: Option<usize>,
) -> Result<JobOutcome, JobFailure> {
    // Resolve every recording before the first expensive inference.
    for each in chosen {
        if context.cancelled() {
            return Err(JobFailure::new(
                "cancelled",
                "speaker detection was cancelled",
            ));
        }
        Sound::speech(each.media, RATE).map_err(|fault| unheard(&each.media.path, &fault))?;
    }
    let mut speakers = project.ai.speakers.clone();
    let mut voices = voices_of(pixels, project)?;
    let mut made = Vec::with_capacity(chosen.len());
    for (index, each) in chosen.iter().enumerate() {
        let transcript = transcript_at(pixels, &each.read.digest).map_err(|message| {
            JobFailure::new(
                "no_transcript",
                format!(
                    "the transcript of media {} cannot be read: {message}",
                    each.media.id
                ),
            )
        })?;
        let assigned = context.portion(
            share(index, chosen.len()),
            share(index + 1, chosen.len()),
            |job| {
                assign(
                    job,
                    each.media,
                    &transcript,
                    &speakers,
                    voices.as_ref(),
                    count,
                )
            },
        )?;
        speakers = assigned.speakers;
        voices = Some(assigned.voices);
        made.push(assigned.transcript);
    }
    let heard = heard(&speakers, &made);
    if heard.is_empty() {
        return Err(JobFailure::new(
            "no_speech",
            "no speech was heard over the words of the media",
        ));
    }
    let mut read = retain_speakers(
        pixels,
        project,
        chosen,
        &made,
        &mut speakers,
        voices.as_mut(),
    );
    tell(context, WRITING, 0.0);
    let voices = voices
        .filter(|prints| !prints.voices.is_empty())
        .map(|prints| analyses::put(pixels, &prints))
        .transpose()
        .map_err(|fault| unwritten("the voice prints of the project", &fault))?;
    let mut changes: Vec<Value> = project_change(project, &speakers, voices.as_deref())
        .into_iter()
        .collect();
    for (each, transcript) in chosen.iter().zip(&made) {
        let digest = analyses::put(pixels, transcript).map_err(|fault| {
            unwritten(
                &format!("the transcript of media {}", each.media.id),
                &fault,
            )
        })?;
        let reference = TranscriptRef {
            digest,
            speakers: true,
            ..each.read.clone()
        };
        if reference != each.read {
            changes.push(set_transcript(&each.media.id, &reference));
        }
        read.push((each.media.id.clone(), each.read.clone()));
    }
    Ok(JobOutcome {
        changes,
        check: unchanged(read, project),
        result: json!({ "speakers": heard }),
        unrecorded: false,
    })
}

/// The job `speakers` with `reset` (§12.2, Reset Speaker Data, p. 850): every speaker taken
/// away from the project (its speakers and its voices) and from the words of every transcript,
/// each transcript then said to have no speakers, one step. A transcript that cannot be read
/// keeps its words.
///
/// # Errors
/// A transcript cannot be written (`failed`).
fn reset_all(pixels: &Store, project: &Project) -> Result<JobOutcome, JobFailure> {
    let mut changes: Vec<Value> = project_change(project, &[], None).into_iter().collect();
    let mut read = Vec::new();
    for media in &project.media {
        let Some(reference) = media.ai.transcript.as_ref() else {
            continue;
        };
        read.push((media.id.clone(), reference.clone()));
        let digest = match transcript_at(pixels, &reference.digest) {
            Ok(transcript) if transcript.words.iter().any(|word| word.speaker.is_some()) => {
                let cleared = without_speakers(&transcript);
                analyses::put(pixels, &cleared).map_err(|fault| {
                    unwritten(&format!("the transcript of media {}", media.id), &fault)
                })?
            }
            _ => reference.digest.clone(),
        };
        let made = TranscriptRef {
            digest,
            speakers: false,
            ..reference.clone()
        };
        if made != *reference {
            changes.push(set_transcript(&media.id, &made));
        }
    }
    Ok(JobOutcome {
        changes,
        check: unchanged(read, project),
        result: json!({ "speakers": [] }),
        unrecorded: false,
    })
}

/// `transcript` with no speaker on any word.
fn without_speakers(transcript: &Transcript) -> Transcript {
    let mut cleared = transcript.clone();
    for word in &mut cleared.words {
        word.speaker = None;
    }
    cleared
}

/// The voice prints of `project`: none where it has none, or where they are of another model or
/// version, or are no voice prints (they are then made anew).
///
/// # Errors
/// They cannot be read from the pixel store (`failed`).
fn voices_of(pixels: &Store, project: &Project) -> Result<Option<VoicePrints>, JobFailure> {
    let Some(digest) = project.ai.voices.as_deref() else {
        return Ok(None);
    };
    let bytes = analysis_at(pixels, digest).map_err(|message| {
        failed(format!(
            "the voice prints of the project cannot be read: {message}"
        ))
    })?;
    Ok(serde_json::from_slice::<VoicePrints>(&bytes)
        .ok()
        .filter(is_ours))
}

/// The speakers of `speakers` whose ids some word of `transcripts` names, in their order, as the
/// result of the job writes them: `{id, name}`.
fn heard(speakers: &[Speaker], transcripts: &[Transcript]) -> Vec<Value> {
    let named: BTreeSet<&str> = transcripts
        .iter()
        .flat_map(|transcript| &transcript.words)
        .filter_map(|word| word.speaker.as_deref())
        .collect();
    speakers
        .iter()
        .filter(|speaker| named.contains(speaker.id.as_str()))
        .map(|speaker| json!({"id": speaker.id, "name": speaker.name}))
        .collect()
}

/// The `set_project_ai` that gives `project` `speakers` and `voices`, of what differs alone;
/// none where nothing does (a change that changes nothing is no step, and alone is refused).
fn project_change(project: &Project, speakers: &[Speaker], voices: Option<&str>) -> Option<Value> {
    let mut change = serde_json::Map::new();
    if project.ai.speakers != speakers {
        change.insert("speakers".to_owned(), json!(speakers));
    }
    if project.ai.voices.as_deref() != voices {
        change.insert("voices".to_owned(), json!(voices));
    }
    if change.is_empty() {
        return None;
    }
    change.insert("op".to_owned(), json!("set_project_ai"));
    Some(Value::Object(change))
}

/// The `set_media_ai` that names `reference` the transcript of `media`.
fn set_transcript(media: &str, reference: &TranscriptRef) -> Value {
    json!({"op": "set_media_ai", "id": media, "transcript": reference})
}

/// The transcripts that a job read, by the ids of their media.
type Read = Vec<(Id, TranscriptRef)>;

/// Whether the project that a job commits to is as the job read it: of the speakers and the
/// voices of `project`, and each media of `read` of the transcript read (a speaker renamed, or a
/// transcript made or edited, while the job ran makes it stale).
fn unchanged(read: Read, project: &Project) -> Box<dyn Fn(&Project) -> bool + Send> {
    let speakers = project.ai.speakers.clone();
    let voices = project.ai.voices.clone();
    Box::new(move |now: &Project| {
        now.ai.speakers == speakers
            && now.ai.voices == voices
            && read
                .iter()
                .all(|(media, reference)| transcript_ref(now, media) == Some(reference))
    })
}

/// The reference of the transcript of `media` in `project`.
fn transcript_ref<'p>(project: &'p Project, media: &str) -> Option<&'p TranscriptRef> {
    project
        .media
        .iter()
        .find(|held| held.id == media)
        .and_then(|held| held.ai.transcript.as_ref())
}

/// That CAM++ is installed, before anything is read (§7.1: a kind that needs a model that is not
/// installed fails at once).
///
/// # Errors
/// It is not (`model`, its id in `result`).
fn require(runtime: &Runtime) -> Result<(), JobFailure> {
    if runtime
        .status(MODEL)
        .is_some_and(|status| status.state.is_present())
    {
        Ok(())
    } else {
        Err(JobFailure {
            reason: "model",
            message: format!("the model {MODEL} is not installed"),
            result: Some(json!({ "model": MODEL })),
        })
    }
}

/// The failure of a run of CAM++ that met `error`: `cancelled` where it was cancelled, else
/// `model`, with the model named.
fn model_failure(error: &InferError) -> JobFailure {
    let reason = error.reason();
    JobFailure {
        reason,
        message: format!("{MODEL}: {error}"),
        result: (reason != "cancelled").then(|| json!({ "model": MODEL })),
    }
}

/// The failure of a job that was cancelled.
fn cancelled() -> JobFailure {
    JobFailure::new("cancelled", "the job was cancelled")
}

/// The failure of a job that could not read or write what it needs.
fn failed(message: String) -> JobFailure {
    JobFailure::new("failed", message)
}

/// The failure of a job of media `media`, whose sound could not be read.
fn unheard(media: &str, fault: &Fault) -> JobFailure {
    failed(format!(
        "the sound of media {media} cannot be read: {}",
        fault.message
    ))
}

/// The failure of a job that could not write `what` into the pixel store.
fn unwritten(what: &str, fault: &Fault) -> JobFailure {
    failed(format!("{what} cannot be written: {}", fault.message))
}

/// The failure of a job asked with fields that it does not take.
fn job_fields(message: &str) -> JobFailure {
    JobFailure::new("job_fields", message)
}

/// The bytes of the analysis `digest` of the pixel store.
fn analysis_at(pixels: &Store, digest: &str) -> Result<Arc<Vec<u8>>, String> {
    let parsed = Digest::parse(digest)
        .ok_or_else(|| format!("{digest} is not the digest of an analysis"))?;
    pixels.analysis(&parsed).map_err(|error| error.to_string())
}

/// The transcript of `digest` in the pixel store, of the version that the engine reads.
fn transcript_at(pixels: &Store, digest: &str) -> Result<Transcript, String> {
    Transcript::from_bytes(&analysis_at(pixels, digest)?)
}

/// Whether `method` is one of this module's: `transcript.edit`.
pub fn is_method(method: &str) -> bool {
    method == "transcript.edit"
}

/// The params of `transcript.edit`.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Edit {
    media: Id,
    changes: Vec<TranscriptChange>,
    /// The revision that the edit was made at: refused as stale where the project is at another.
    #[serde(default)]
    revision: Option<u64>,
}

/// What `transcript.edit` takes, as its refusals say it.
const EDIT_TAKES: &str =
    r#"{"media": "m1", "changes": [{"kind": "delete", "from": 3, "to": 5}, ...], "revision"?: 12}"#;

/// `transcript.edit {media, changes, revision?}` → `{revision, digest}` (§12.2, §12.3): the
/// changes applied to the media's transcript in their order (`Transcript::changed`), the
/// transcript put in the pixel store and named by one `set_media_ai {transcript}`, one step of
/// the one who asked (none where it changes nothing); `digest` the transcript's then. A speaker
/// given words is one of the project's.
pub async fn call(
    engine: &Engine,
    connection: &mut Connection,
    kind: Kind,
    id: &RawValue,
    method: &str,
    params: Option<&RawValue>,
) -> Result<Reply, Reply> {
    if method != "transcript.edit" {
        return Err(Fault::new(
            rpc::METHOD_NOT_FOUND,
            format!("there is no method {method}"),
        )
        .into());
    }
    let asked: Edit = rpc::params(method, EDIT_TAKES, params)?;
    if asked.changes.is_empty() {
        return Err(Fault::params(format!(
            "transcript.edit takes one change at least: {EDIT_TAKES}"
        ))
        .into());
    }
    let parts = engine.video_parts();
    let result = blocking(move || edit(&parts, kind, &asked)).await?;
    Ok(answer(connection, id, &result))
}

/// `transcript.edit` worked out on the project as it is, and applied where the media's
/// transcript is still the one it read.
///
/// # Errors
/// `-32001` with reason `stale_revision` where `revision` is given and the project is at
/// another, or `stale` where the media's transcript changed while the edit was worked out; and
/// as [`worked_out`] and `transaction.apply`.
fn edit(parts: &VideoParts, kind: Kind, asked: &Edit) -> Result<Value, Fault> {
    let project = {
        let state = parts.state.blocking_lock();
        let now = state.revision();
        if let Some(expected) = asked.revision.filter(|expected| *expected != now) {
            return Err(crate::session::stale_revision(expected, now));
        }
        state.snapshot()
    };
    let worked = worked_out(&parts.pixels, &project, asked)?;
    let mut state = parts.state.blocking_lock();
    still_read(&state.snapshot(), &asked.media, &worked.read)?;
    let revision = if let Some(made) = &worked.made {
        state.apply_for(kind, vec![set_transcript(&asked.media, made)])?
    } else {
        state.revision()
    };
    drop(state);
    let digest = worked.made.as_ref().unwrap_or(&worked.read).digest.clone();
    Ok(json!({"revision": revision, "digest": digest}))
}

/// What an edit of a transcript read, and what it made: the reference of the transcript changed
/// and put, none where the changes change nothing.
struct Worked {
    read: TranscriptRef,
    made: Option<TranscriptRef>,
}

/// The changes of `asked` applied to the transcript of its media in `project`, and the result put
/// in `pixels`: its reference keeps the language, the engine and the media of the one read, and
/// says that its words were given speakers where the one read did or where a word has one now.
///
/// # Errors
/// `-32602` where there is no such media (`missing`, with `media`) or it has no transcript
/// (`no_transcript`, with `media`); `-32002` where its transcript cannot be read or written;
/// `-32001` where a change is refused, as an operation of a transaction is (its place in `index`,
/// beside the reason): one that does not fit the words (`out_of_range`, `what: "transcript"`), or
/// one that gives words a speaker that the project has not (`missing`, `what: "speaker"`).
fn worked_out(pixels: &Store, project: &Project, asked: &Edit) -> Result<Worked, Fault> {
    let media = project
        .media
        .iter()
        .find(|held| held.id == asked.media)
        .ok_or_else(|| {
            Fault::params(format!("there is no media {} in the project", asked.media))
                .with_data(json!({"reason": "missing", "media": asked.media}))
        })?;
    let read = media.ai.transcript.clone().ok_or_else(|| {
        Fault::params(format!("the media {} has no transcript", asked.media))
            .with_data(json!({"reason": "no_transcript", "media": asked.media}))
    })?;
    let before = transcript_at(pixels, &read.digest).map_err(|message| {
        Fault::new(
            rpc::CANNOT_READ,
            format!(
                "the transcript of media {} cannot be read: {message}",
                asked.media
            ),
        )
    })?;
    let mut after = before.clone();
    for (index, change) in asked.changes.iter().enumerate() {
        if let TranscriptChange::Speaker {
            speaker: Some(speaker),
            ..
        } = change
        {
            if !project.ai.speakers.iter().any(|held| held.id == *speaker) {
                return Err(refused(
                    index,
                    &OpError::Missing {
                        what: "speaker",
                        id: speaker.clone(),
                    },
                ));
            }
        }
        after = after
            .changed(std::slice::from_ref(change))
            .map_err(|error| refused(index, &error))?;
    }
    let speakers = read.speakers || after.words.iter().any(|word| word.speaker.is_some());
    if after == before && speakers == read.speakers {
        return Ok(Worked { read, made: None });
    }
    let digest = analyses::put(pixels, &after)?;
    let made = TranscriptRef {
        digest,
        speakers,
        ..read.clone()
    };
    Ok(Worked {
        made: Some(made).filter(|made| *made != read),
        read,
    })
}

/// That the transcript of `media` in `now` is still `read`, which an edit was worked out on.
///
/// # Errors
/// It is not (`-32001`, reason `stale`, with `media`): nothing is applied.
fn still_read(now: &Project, media: &str, read: &TranscriptRef) -> Result<(), Fault> {
    if transcript_ref(now, media) == Some(read) {
        Ok(())
    } else {
        Err(Fault::new(
            rpc::REFUSED,
            format!(
                "the transcript of media {media} changed while the edit was worked out, so \
                 nothing was applied"
            ),
        )
        .with_data(json!({"reason": "stale", "media": media})))
    }
}

/// The refusal of the change at `index` of an edit, as a transaction refuses an operation: the
/// error's reason and fields, its message, and `index`.
fn refused(index: usize, error: &OpError) -> Fault {
    let mut data = serde_json::to_value(error).unwrap_or(Value::Null);
    if let Some(fields) = data.as_object_mut() {
        fields.insert("index".to_owned(), json!(index));
    }
    Fault::new(
        rpc::REFUSED,
        format!("change {index} of the transcript was refused: {error}"),
    )
    .with_data(data)
}

/// Run `work` on a thread of its own, where it may block: read and write the pixel store, and
/// lock the state.
async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, Fault> + Send + 'static,
) -> Result<T, Fault> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| Fault::new(rpc::CANNOT_READ, error.to_string()))?
}

/// Answer the request `id` with `result`.
fn answer(connection: &Connection, id: &RawValue, result: &Value) -> Reply {
    match connection.queue(rpc::result_line(id, result)) {
        Ok(()) => Reply::Queued,
        Err(closed) => Reply::Refused(closed),
    }
}

#[cfg(test)]
mod tests {
    //! Bounds of these tests, guessed until they are run:
    //!
    //! | test | bound |
    //! |---|---|
    //! | the centroid of prints that are one print | its cosine with that print above 0.9999 |
    //! | a voice moved toward the windows heard of it | its second axis above 0 and below theirs, its length 1 within 1e-5 |
    //! | prints of the windows read | the clusters of axes of CAM++'s fake, as told by the cosine above 0.9999 |

    use std::cell::Cell;

    use clavilux_infer::{Output, OutputData};
    use clavilux_model::transcript::TRANSCRIPT_VERSION;
    use sha2::{Digest as _, Sha256};

    use super::*;

    /// The floats of a print of CAM++ (§8.2).
    const PRINT: usize = 192;

    /// A print of one axis.
    fn axis(at: usize) -> Vec<f32> {
        let mut print = vec![0.0; PRINT];
        print[at] = 1.0;
        print
    }

    /// A print of axis `at` leaning toward axis `toward` by `amount`, of length 1.
    fn leaning(at: usize, toward: usize, amount: f32) -> Vec<f32> {
        let length = amount.mul_add(amount, 1.0).sqrt();
        let mut print = vec![0.0; PRINT];
        print[at] = 1.0 / length;
        print[toward] = amount / length;
        print
    }

    /// `prints` of windows every 0.75 s from the start of the media, one after another.
    fn printed_by(prints: Vec<Vec<f32>>) -> Printed {
        let windows = (0..prints.len())
            .map(|at| Window {
                start: at * STEP,
                end: at * STEP + WINDOW,
            })
            .collect();
        Printed { windows, prints }
    }

    /// A word over the middle of window `at` of [`printed_by`]: 0.1 s on either side of it.
    fn word_over(text: &str, at: usize) -> Word {
        word_at_us(text, us_of(at * STEP + WINDOW / 2))
    }

    /// A word of 0.2 s whose middle is at `middle_us`.
    fn word_at_us(text: &str, middle_us: i64) -> Word {
        Word {
            start_us: middle_us - 100_000,
            end_us: middle_us + 100_000,
            text: text.to_owned(),
            confidence: 1.0,
            joined: false,
            silence: false,
            deleted: false,
            speaker: None,
        }
    }

    /// A transcript of `words`, in one sentence.
    fn transcript_of(words: Vec<Word>) -> Transcript {
        let length = u32::try_from(words.len()).unwrap();
        Transcript {
            version: TRANSCRIPT_VERSION,
            kind: "transcript".to_owned(),
            media: "0".repeat(64),
            language: "en".to_owned(),
            engine: "test".to_owned(),
            words,
            sentences: vec![[0, length]],
        }
    }

    /// The speakers of the words of `transcript`.
    fn speakers_of(transcript: &Transcript) -> Vec<Option<&str>> {
        transcript
            .words
            .iter()
            .map(|word| word.speaker.as_deref())
            .collect()
    }

    fn speaker(id: &str, name: &str) -> Speaker {
        Speaker {
            id: id.to_owned(),
            name: name.to_owned(),
        }
    }

    fn voice(speaker: &str, centroid: Vec<f32>, count: u32) -> Voice {
        Voice {
            speaker: speaker.to_owned(),
            centroid,
            count,
        }
    }

    fn prints_of(voices: Vec<Voice>) -> VoicePrints {
        VoicePrints {
            version: PRINTS_VERSION,
            kind: PRINTS_KIND.to_owned(),
            model: PRINTS_MODEL.to_owned(),
            voices,
        }
    }

    /// The hexadecimal SHA-256 of the bytes of `centroid`, as new speakers are named by.
    fn digest_of(centroid: &[f32]) -> String {
        let bytes: Vec<u8> = centroid
            .iter()
            .flat_map(|value| value.to_le_bytes())
            .collect();
        format!("{:x}", Sha256::digest(&bytes))
    }

    /// The sample project, its media `m1` of `transcript` (put in `store`), of the speakers
    /// `speakers` and the voices `voices`.
    fn project_with(
        store: &Store,
        transcript: &Transcript,
        speakers: Vec<Speaker>,
        voices: Option<&VoicePrints>,
    ) -> Project {
        let mut project = Project::sample();
        let digest = analyses::put(store, transcript).unwrap();
        project.media[0].ai.transcript = Some(TranscriptRef {
            digest,
            language: "en".to_owned(),
            engine: "test".to_owned(),
            of: "0".repeat(64),
            speakers: transcript.words.iter().any(|word| word.speaker.is_some()),
        });
        project.ai.speakers = speakers;
        project.ai.voices = voices.map(|voices| analyses::put(store, voices).unwrap());
        project
    }

    /// The sound of the tests: silence of as many samples as asked, and the spans asked.
    #[derive(Default)]
    struct Tape {
        asked: Vec<(i64, i64)>,
    }

    impl Sounding for Tape {
        fn samples(&mut self, from_us: i64, to_us: i64) -> Result<Vec<f32>, Fault> {
            self.asked.push((from_us, to_us));
            let count = usize::try_from((to_us - from_us).max(0) * 2 / 125).unwrap_or(0);
            Ok(vec![0.0; count])
        }
    }

    /// The job of the tests: the shares told, cancelled once `stop_after` shares are told.
    #[derive(Default)]
    struct Watch {
        shares: Vec<f64>,
        stop_after: Option<usize>,
    }

    impl Printing for Watch {
        fn stopped(&self) -> bool {
            self.stop_after
                .is_some_and(|after| self.shares.len() >= after)
        }

        fn told(&mut self, share: f64) {
            self.shares.push(share);
        }
    }

    /// An answer of CAM++ of `print`.
    fn embedded(print: Vec<f32>) -> Vec<Output> {
        vec![Output {
            name: "embedding".to_owned(),
            shape: vec![1, 192],
            data: OutputData::F32(print),
        }]
    }

    #[test]
    fn speech_is_printed_in_windows_of_a_second_and_a_half_every_three_quarters() {
        assert_eq!(
            windows_in(&(0..48_000)),
            [
                Window {
                    start: 0,
                    end: 24_000
                },
                Window {
                    start: 12_000,
                    end: 36_000
                },
                Window {
                    start: 24_000,
                    end: 48_000
                },
            ]
        );
        assert_eq!(
            windows_in(&(16_000..56_000)),
            [
                Window {
                    start: 16_000,
                    end: 40_000
                },
                Window {
                    start: 28_000,
                    end: 52_000
                },
                Window {
                    start: 32_000,
                    end: 56_000
                },
            ]
        );
        assert_eq!(
            windows_in(&(1_000..17_000)),
            [Window {
                start: 1_000,
                end: 17_000
            }]
        );
        assert_eq!(windows_in(&(0..6_000)), [] as [Window; 0]);
    }

    #[test]
    fn the_windows_of_long_speech_are_read_thirty_seconds_at_a_time() {
        let windows = windows_in(&(0..1_200_000));
        let runs = read_together(&windows);
        assert_eq!(runs.first(), Some(&(0..39)), "39 windows end by 30 s");
        assert_eq!(runs.last().map(|run| run.end), Some(windows.len()));
        for run in &runs {
            let first = windows[run.start].start;
            assert!(windows[run.end - 1].end - first <= READ_MOST, "{run:?}");
        }
        for pair in runs.windows(2) {
            assert_eq!(pair[0].end, pair[1].start);
        }
        assert_eq!(read_together(&[]), [] as [Range<usize>; 0]);
    }

    #[test]
    fn each_window_of_the_speech_is_printed_of_the_sound_read_once_for_its_run() {
        let calls = Cell::new(0_usize);
        let run = |_inputs: Vec<Input>| -> Result<Vec<Output>, InferError> {
            let call = calls.get();
            calls.set(call + 1);
            Ok(embedded(if call < 3 { axis(0) } else { axis(1) }))
        };
        let mut tape = Tape::default();
        let mut watch = Watch::default();
        let segments = [0..48_000, 64_000..88_000];
        let taken = printed(&mut watch, &mut tape, "m1", &segments, &run).unwrap();
        assert_eq!(
            tape.asked,
            [(0, 3_000_000), (4_000_000, 5_500_000)],
            "the windows of a segment are read together"
        );
        assert_eq!(calls.get(), 4);
        assert_eq!(
            taken.windows,
            [
                Window {
                    start: 0,
                    end: 24_000
                },
                Window {
                    start: 12_000,
                    end: 36_000
                },
                Window {
                    start: 24_000,
                    end: 48_000
                },
                Window {
                    start: 64_000,
                    end: 88_000
                },
            ]
        );
        assert_eq!(watch.shares, [0.25, 0.5, 0.75, 1.0]);
        let words = vec![word_at_us("one", 750_000), word_at_us("two", 4_750_000)];
        let made = assigned(&transcript_of(words), &taken, &[], None, None);
        assert_eq!(made.speakers.len(), 2);
        assert_eq!(
            speakers_of(&made.transcript),
            [
                Some(made.speakers[0].id.as_str()),
                Some(made.speakers[1].id.as_str())
            ]
        );
        assert!(cluster::cosine(&made.voices.voices[0].centroid, &axis(0)) > 0.9999);
        assert_eq!(made.voices.voices[1].count, 1);
    }

    #[test]
    fn printing_stops_at_the_next_window_once_the_job_is_cancelled() {
        let calls = Cell::new(0_usize);
        let run = |_inputs: Vec<Input>| -> Result<Vec<Output>, InferError> {
            calls.set(calls.get() + 1);
            Ok(embedded(axis(0)))
        };
        let mut watch = Watch {
            stop_after: Some(1),
            ..Watch::default()
        };
        let failure = printed(
            &mut watch,
            &mut Tape::default(),
            "m1",
            std::slice::from_ref(&(0..48_000)),
            &run,
        )
        .err()
        .map(|failure| failure.reason);
        assert_eq!((failure, calls.get()), (Some("cancelled"), 1));
    }

    #[test]
    fn a_failed_run_of_cam_fails_the_job_as_the_model_and_a_cancelled_one_as_cancelled() {
        let refused = |error: InferError| {
            let run = move |_inputs: Vec<Input>| -> Result<Vec<Output>, InferError> {
                Err(error.clone())
            };
            printed(
                &mut Watch::default(),
                &mut Tape::default(),
                "m1",
                std::slice::from_ref(&(0..24_000)),
                &run,
            )
            .err()
            .map(|failure| (failure.reason, failure.result))
        };
        assert_eq!(
            refused(InferError::Run("broken".to_owned())),
            Some(("model_run", Some(json!({"model": "campplus_zh_en"}))))
        );
        assert_eq!(refused(InferError::Cancelled), Some(("cancelled", None)));
    }

    #[test]
    fn two_voices_give_two_new_speakers_and_each_word_the_one_of_the_window_over_its_middle() {
        let prints = vec![
            axis(0),
            axis(0),
            axis(0),
            axis(0),
            axis(1),
            axis(1),
            axis(1),
            axis(1),
        ];
        let words: Vec<Word> = (0..8).map(|at| word_over("word", at)).collect();
        let made = assigned(&transcript_of(words), &printed_by(prints), &[], None, None);
        assert_eq!(made.speakers.len(), 2);
        let (first, second) = (made.speakers[0].id.as_str(), made.speakers[1].id.as_str());
        assert_ne!(first, second);
        assert_eq!(
            speakers_of(&made.transcript),
            [
                Some(first),
                Some(first),
                Some(first),
                Some(first),
                Some(second),
                Some(second),
                Some(second),
                Some(second),
            ]
        );
        let names: Vec<&str> = made
            .speakers
            .iter()
            .map(|speaker| speaker.name.as_str())
            .collect();
        assert_eq!(names, ["", ""]);
        let heard: Vec<(&str, u32)> = made
            .voices
            .voices
            .iter()
            .map(|voice| (voice.speaker.as_str(), voice.count))
            .collect();
        assert_eq!(heard, [(first, 4), (second, 4)]);
        assert!(cluster::cosine(&made.voices.voices[0].centroid, &axis(0)) > 0.9999);
        assert!(cluster::cosine(&made.voices.voices[1].centroid, &axis(1)) > 0.9999);
        assert_eq!(
            (
                made.voices.version,
                made.voices.kind.as_str(),
                made.voices.model.as_str()
            ),
            (1, "voices", "campplus_zh_en/1")
        );
    }

    #[test]
    fn a_voice_near_one_of_the_project_is_given_its_speaker_and_moves_it_by_its_windows() {
        let known = speaker("sp-0000aaaa", "Ann");
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let near = leaning(0, 1, 0.2);
        let prints = vec![near.clone(); 4];
        let words: Vec<Word> = (0..4).map(|at| word_over("yes", at)).collect();
        let made = assigned(
            &transcript_of(words),
            &printed_by(prints),
            std::slice::from_ref(&known),
            Some(&library),
            None,
        );
        assert_eq!(made.speakers, std::slice::from_ref(&known));
        assert_eq!(speakers_of(&made.transcript), [Some("sp-0000aaaa"); 4]);
        let moved = &made.voices.voices[0];
        assert_eq!(
            (
                moved.speaker.as_str(),
                moved.count,
                made.voices.voices.len()
            ),
            ("sp-0000aaaa", 16, 1)
        );
        assert!(
            moved.centroid[1] > 0.0 && moved.centroid[1] < near[1],
            "{:?}",
            &moved.centroid[..2]
        );
        let length = moved
            .centroid
            .iter()
            .map(|value| value * value)
            .sum::<f32>()
            .sqrt();
        assert!((length - 1.0).abs() < 1e-5, "{length}");
    }

    #[test]
    fn a_new_speaker_is_named_sp_and_8_hex_of_the_sha_256_of_its_centroid_and_has_no_name() {
        let made = assigned(
            &transcript_of(vec![word_over("hi", 0)]),
            &printed_by(vec![axis(3), axis(3)]),
            &[],
            None,
            None,
        );
        let voice = &made.voices.voices[0];
        let id = format!("sp-{}", &digest_of(&voice.centroid)[..8]);
        assert_eq!(made.speakers, [speaker(&id, "")]);
        assert_eq!(voice.speaker, id);
        assert_eq!(speakers_of(&made.transcript), [Some(id.as_str())]);
    }

    #[test]
    fn a_new_speaker_whose_id_is_held_takes_the_next_8_hex_of_the_digest() {
        let centroid = axis(3);
        let digest = digest_of(&centroid);
        assert_eq!(new_id(&centroid, &[]), format!("sp-{}", &digest[..8]));
        let held = [speaker(&format!("sp-{}", &digest[..8]), "Ann")];
        assert_eq!(new_id(&centroid, &held), format!("sp-{}", &digest[8..16]));
    }

    #[test]
    fn count_tells_as_many_speakers_apart_however_unlike_their_voices() {
        let prints = vec![axis(0), axis(0), axis(1), axis(1)];
        let words: Vec<Word> = (0..4).map(|at| word_over("so", at)).collect();
        let one = assigned(
            &transcript_of(words.clone()),
            &printed_by(prints.clone()),
            &[],
            None,
            Some(1),
        );
        assert_eq!(one.speakers.len(), 1);
        let id = one.speakers[0].id.as_str();
        assert_eq!(speakers_of(&one.transcript), [Some(id); 4]);
        assert_eq!(one.voices.voices[0].count, 4);
        let two = assigned(
            &transcript_of(words),
            &printed_by(prints),
            &[],
            None,
            Some(2),
        );
        assert_eq!(two.speakers.len(), 2);
    }

    #[test]
    fn many_prints_are_clustered_by_a_sample_and_the_rest_take_the_nearest_cluster() {
        let prints = vec![
            axis(0),
            leaning(0, 2, 0.1),
            axis(1),
            axis(1),
            leaning(0, 3, 0.1),
            leaning(1, 2, 0.1),
        ];
        let clusters = clusters_within(&prints, None, 2);
        let members: Vec<&[usize]> = clusters
            .iter()
            .map(|cluster| cluster.windows.as_slice())
            .collect();
        assert_eq!(members, [&[0, 1, 4][..], &[2, 3, 5][..]]);
        assert!(cluster::cosine(&clusters[1].centroid, &axis(1)) > 0.9);
        let whole = clusters_within(&prints, None, 6);
        let members: Vec<&[usize]> = whole
            .iter()
            .map(|cluster| cluster.windows.as_slice())
            .collect();
        assert_eq!(members, [&[0, 1, 4][..], &[2, 3, 5][..]]);
    }

    #[test]
    fn a_word_that_no_window_is_over_takes_the_nearest_within_a_second_and_a_silence_none() {
        // The windows of two prints end at 2.25 s.
        let near = Word {
            start_us: 2_600_000,
            end_us: 2_800_000,
            ..word_over("near", 0)
        };
        let far = Word {
            start_us: 4_000_000,
            end_us: 4_200_000,
            ..word_over("far", 0)
        };
        let pause = Word {
            silence: true,
            text: String::new(),
            ..word_over("", 1)
        };
        let made = assigned(
            &transcript_of(vec![word_over("over", 0), near, far, pause]),
            &printed_by(vec![axis(0), axis(0)]),
            &[],
            None,
            None,
        );
        let id = made.speakers[0].id.as_str();
        assert_eq!(
            speakers_of(&made.transcript),
            [Some(id), Some(id), None, None]
        );
    }

    #[test]
    fn a_sound_of_no_speech_gives_no_word_a_speaker_and_leaves_the_voices_as_they_were() {
        let known = speaker("sp-0000aaaa", "");
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let mut words = vec![word_over("hm", 0)];
        words[0].speaker = Some("sp-0000aaaa".to_owned());
        let made = assigned(
            &transcript_of(words),
            &printed_by(Vec::new()),
            std::slice::from_ref(&known),
            Some(&library),
            None,
        );
        assert_eq!(speakers_of(&made.transcript), [None]);
        assert_eq!(made.voices, library);
        assert_eq!(made.speakers, std::slice::from_ref(&known));
    }

    #[test]
    fn a_voice_of_a_speaker_that_the_project_no_longer_has_is_not_heard_again() {
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let made = assigned(
            &transcript_of(vec![word_over("hm", 0)]),
            &printed_by(vec![axis(0)]),
            &[],
            Some(&library),
            None,
        );
        assert_eq!(made.speakers.len(), 1);
        assert_ne!(made.speakers[0].id, "sp-0000aaaa");
        assert_eq!(made.voices.voices.len(), 1);
        assert_eq!(made.voices.voices[0].speaker, made.speakers[0].id);
    }

    #[test]
    fn voices_of_another_model_are_not_heard_and_not_kept() {
        let known = speaker("sp-0000aaaa", "Ann");
        let other = VoicePrints {
            model: "wespeaker/1".to_owned(),
            ..prints_of(vec![voice("sp-0000aaaa", axis(0), 12)])
        };
        let made = assigned(
            &transcript_of(vec![word_over("hm", 0)]),
            &printed_by(vec![axis(0)]),
            std::slice::from_ref(&known),
            Some(&other),
            None,
        );
        assert_eq!(made.speakers.len(), 2, "the voice of Ann is not known");
        assert_eq!(made.speakers[0], known);
        assert_eq!(made.voices.voices.len(), 1);
        assert_eq!(made.voices.voices[0].speaker, made.speakers[1].id);
        assert_eq!(made.voices.model, "campplus_zh_en/1");
    }

    #[test]
    fn reset_takes_every_speaker_away_from_the_words_of_every_transcript_and_from_the_project() {
        let store = Store::in_memory();
        let mut said = transcript_of(vec![word_over("one", 0), word_over("two", 1)]);
        said.words[0].speaker = Some("sp-0000aaaa".to_owned());
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let project = project_with(
            &store,
            &said,
            vec![speaker("sp-0000aaaa", "Ann")],
            Some(&library),
        );
        let outcome = reset_all(&store, &project).unwrap();
        assert_eq!(outcome.changes.len(), 2, "{:?}", outcome.changes);
        assert_eq!(
            outcome.changes[0],
            json!({"op": "set_project_ai", "speakers": [], "voices": null})
        );
        let set = &outcome.changes[1];
        assert_eq!(
            (set["op"].as_str(), set["id"].as_str()),
            (Some("set_media_ai"), Some("m1"))
        );
        assert_eq!(set["transcript"].get("speakers"), None, "{set}");
        let cleared = transcript_at(&store, set["transcript"]["digest"].as_str().unwrap()).unwrap();
        assert_eq!(speakers_of(&cleared), [None, None]);
        assert_eq!(cleared.words[0].text, "one");
        assert_eq!(outcome.result, json!({"speakers": []}));
        assert!((outcome.check)(&project));
        let mut renamed = project.clone();
        renamed.ai.speakers[0].name = "Bea".to_owned();
        assert!(!(outcome.check)(&renamed));
    }

    #[test]
    fn reset_of_a_project_that_has_no_speaker_changes_nothing() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let outcome = reset_all(&store, &project).unwrap();
        assert_eq!(outcome.changes, [] as [Value; 0]);
    }

    #[test]
    fn reset_says_a_transcript_whose_words_have_no_speaker_has_none_without_writing_it_again() {
        let store = Store::in_memory();
        let mut project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            vec![speaker("sp-0000aaaa", "")],
            None,
        );
        let read = project.media[0].ai.transcript.clone().unwrap();
        project.media[0].ai.transcript = Some(TranscriptRef {
            speakers: true,
            ..read.clone()
        });
        let outcome = reset_all(&store, &project).unwrap();
        assert_eq!(
            outcome.changes,
            [
                json!({"op": "set_project_ai", "speakers": []}),
                set_transcript("m1", &read),
            ]
        );
    }

    #[test]
    fn the_job_takes_media_and_count_or_reset_alone() {
        let reason = |params: &Value| Asked::of(params).err().map(|failure| failure.reason);
        assert_eq!(reason(&json!({"kind": "speakers"})), None);
        assert_eq!(
            reason(&json!({"kind": "speakers", "media": ["m1"], "count": 2})),
            None
        );
        assert_eq!(reason(&json!({"kind": "speakers", "reset": true})), None);
        for refused in [
            json!({"kind": "speakers", "reset": true, "media": ["m1"]}),
            json!({"kind": "speakers", "reset": true, "count": 2}),
            json!({"kind": "speakers", "count": 0}),
            json!({"kind": "speakers", "count": -1}),
            json!({"kind": "speakers", "media": []}),
            json!({"kind": "speakers", "media": "m1"}),
            json!({"kind": "speakers", "language": "en"}),
        ] {
            assert_eq!(reason(&refused), Some("job_fields"), "{refused}");
        }
    }

    #[test]
    fn the_media_asked_are_taken_once_each_and_refused_where_not_there_or_not_transcribed() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let ids = |taken: Vec<Chosen<'_>>| -> Vec<String> {
            taken
                .into_iter()
                .map(|each| each.media.id.clone())
                .collect()
        };
        let reason = |result: Result<Vec<Chosen<'_>>, JobFailure>| {
            result.err().map(|failure| failure.reason)
        };
        assert_eq!(ids(chosen(&project, None).unwrap()), ["m1"]);
        let twice = ["m1".to_owned(), "m1".to_owned()];
        assert_eq!(ids(chosen(&project, Some(&twice[..])).unwrap()), ["m1"]);
        let missing = ["m9".to_owned()];
        assert_eq!(
            reason(chosen(&project, Some(&missing[..]))),
            Some("no_media")
        );
        let bare = Project::sample();
        assert_eq!(reason(chosen(&bare, None)), Some("no_transcript"));
        let first = ["m1".to_owned()];
        assert_eq!(
            reason(chosen(&bare, Some(&first[..]))),
            Some("no_transcript")
        );
    }

    #[test]
    fn a_transcript_of_another_file_or_of_media_without_sound_is_passed_over_or_refused() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let reason = |result: Result<Vec<Chosen<'_>>, JobFailure>| {
            result.err().map(|failure| failure.reason)
        };
        let first = ["m1".to_owned()];
        let mut replaced = project.clone();
        replaced.media[0].identity.digest = "1".repeat(64);
        assert_eq!(reason(chosen(&replaced, None)), Some("no_transcript"));
        assert_eq!(
            reason(chosen(&replaced, Some(&first[..]))),
            Some("no_transcript")
        );
        let mut silent = project.clone();
        silent.media[0].facts.audio = None;
        assert_eq!(reason(chosen(&silent, None)), Some("no_transcript"));
        assert_eq!(
            chosen(&silent, Some(&first[..])).map(|taken| taken.len()),
            Ok(1),
            "a media named is asked of its sound, whose lack the speech of it tells"
        );
    }

    #[test]
    fn the_project_is_changed_only_in_what_differs_and_the_result_names_the_speakers_heard() {
        let project = Project::sample();
        assert_eq!(project_change(&project, &[], None), None);
        let found = [speaker("sp-0000aaaa", "")];
        let voices = "a".repeat(64);
        assert_eq!(
            project_change(&project, &found, Some(voices.as_str())),
            Some(json!({
                "op": "set_project_ai",
                "speakers": [{"id": "sp-0000aaaa"}],
                "voices": voices
            }))
        );
        let mut said = transcript_of(vec![word_over("a", 0), word_over("b", 1)]);
        said.words[0].speaker = Some("sp-2".to_owned());
        said.words[1].speaker = Some("sp-1".to_owned());
        let list = [
            speaker("sp-1", "Ann"),
            speaker("sp-2", ""),
            speaker("sp-3", "Cy"),
        ];
        assert_eq!(
            heard(&list, &[said]),
            [
                json!({"id": "sp-1", "name": "Ann"}),
                json!({"id": "sp-2", "name": ""})
            ]
        );
    }

    #[test]
    fn the_voices_of_the_project_are_read_where_they_are_ours_and_else_made_anew() {
        let store = Store::in_memory();
        let transcript = transcript_of(vec![word_over("one", 0)]);
        let library = prints_of(vec![voice("sp-0000aaaa", axis(0), 12)]);
        let project = project_with(&store, &transcript, Vec::new(), Some(&library));
        assert_eq!(voices_of(&store, &project), Ok(Some(library.clone())));
        let older = VoicePrints {
            version: 0,
            ..library
        };
        let project = project_with(&store, &transcript, Vec::new(), Some(&older));
        assert_eq!(voices_of(&store, &project), Ok(None));
        let mut lost = project.clone();
        lost.ai.voices = Some("b".repeat(64));
        assert_eq!(
            voices_of(&store, &lost).err().map(|failure| failure.reason),
            Some("failed")
        );
    }

    #[test]
    fn an_edit_puts_the_transcript_changed_and_names_it_where_it_changes() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0), word_over("two", 1)]),
            vec![speaker("sp-0000aaaa", "Ann")],
            None,
        );
        let asked = Edit {
            media: "m1".to_owned(),
            changes: vec![
                TranscriptChange::Delete { from: 1, to: 2 },
                TranscriptChange::Speaker {
                    from: 0,
                    to: 1,
                    speaker: Some("sp-0000aaaa".to_owned()),
                },
            ],
            revision: None,
        };
        let worked = worked_out(&store, &project, &asked).unwrap();
        let made = worked.made.clone().expect("a transcript changed");
        assert_ne!(made.digest, worked.read.digest);
        assert!(made.speakers);
        assert_eq!(
            (
                made.language.as_str(),
                made.engine.as_str(),
                made.of.as_str()
            ),
            ("en", "test", worked.read.of.as_str())
        );
        let stored = transcript_at(&store, &made.digest).unwrap();
        assert_eq!(speakers_of(&stored), [Some("sp-0000aaaa"), None]);
        assert!(stored.words[1].deleted);
        let again = Edit {
            changes: vec![TranscriptChange::Undelete { from: 0, to: 1 }],
            ..asked
        };
        let unchanged = worked_out(&store, &project, &again).unwrap();
        assert!(
            unchanged.made.is_none(),
            "a change that changes nothing names nothing new"
        );
    }

    #[test]
    fn an_edit_is_refused_of_media_not_there_not_transcribed_or_of_a_speaker_not_the_projects() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let refusal = |project: &Project, media: &str, change: TranscriptChange| {
            let asked = Edit {
                media: media.to_owned(),
                changes: vec![change],
                revision: None,
            };
            worked_out(&store, project, &asked)
                .err()
                .expect("a refusal")
        };
        let delete = || TranscriptChange::Delete { from: 0, to: 1 };
        let missing = refusal(&project, "m9", delete());
        assert_eq!(
            (missing.code, missing.data),
            (
                rpc::INVALID_PARAMS,
                Some(json!({"reason": "missing", "media": "m9"}))
            )
        );
        let bare = refusal(&Project::sample(), "m1", delete());
        assert_eq!(
            (bare.code, bare.data),
            (
                rpc::INVALID_PARAMS,
                Some(json!({"reason": "no_transcript", "media": "m1"}))
            )
        );
        let stranger = refusal(
            &project,
            "m1",
            TranscriptChange::Speaker {
                from: 0,
                to: 1,
                speaker: Some("sp-0000bbbb".to_owned()),
            },
        );
        let data = stranger.data.expect("the refusal's fields");
        assert_eq!(
            (
                stranger.code,
                &data["index"],
                &data["reason"],
                &data["what"]
            ),
            (
                rpc::REFUSED,
                &json!(0),
                &json!("missing"),
                &json!("speaker")
            )
        );
        let past = refusal(&project, "m1", TranscriptChange::Delete { from: 0, to: 2 });
        let data = past.data.expect("the refusal's fields");
        assert_eq!(
            (&data["reason"], &data["what"], &data["index"]),
            (&json!("out_of_range"), &json!("transcript"), &json!(0))
        );
    }

    #[test]
    fn an_edit_is_refused_as_stale_where_the_transcript_is_not_the_one_that_it_read() {
        let store = Store::in_memory();
        let project = project_with(
            &store,
            &transcript_of(vec![word_over("one", 0)]),
            Vec::new(),
            None,
        );
        let asked = Edit {
            media: "m1".to_owned(),
            changes: vec![TranscriptChange::Delete { from: 0, to: 1 }],
            revision: None,
        };
        let worked = worked_out(&store, &project, &asked).unwrap();
        assert_eq!(still_read(&project, "m1", &worked.read), Ok(()));
        let edited = project_with(
            &store,
            &transcript_of(vec![word_over("won", 0)]),
            Vec::new(),
            None,
        );
        let stale = still_read(&edited, "m1", &worked.read).unwrap_err();
        assert_eq!(
            (stale.code, stale.data),
            (
                rpc::REFUSED,
                Some(json!({"reason": "stale", "media": "m1"}))
            )
        );
        let mut cleared = project.clone();
        cleared.media[0].ai.transcript = None;
        assert_eq!(
            still_read(&cleared, "m1", &worked.read)
                .err()
                .map(|fault| fault.code),
            Some(rpc::REFUSED)
        );
    }
}

//! The waveform of a part of a file, made in chunks: fixed spans of [`CHUNK_SECONDS`] of the
//! media, each made on demand by seeking the decoder to its first sample, and kept in the cache
//! beside the waveforms of whole files. So a part of a file of hours is shown without decoding
//! the whole of it, and what is held is what was asked for; and a file whose whole waveform is
//! more than one message (`too_large`) is shown a part at a time.
//!
//! A chunk is the bins `c × CHUNK_BINS` to `(c + 1) × CHUNK_BINS` of the waveform (the last
//! one shorter), of the samples `c × CHUNK_SECONDS × rate` to before `(c + 1) × CHUNK_SECONDS
//! × rate`: its first sample is the first of its first bin, so no bin is shared by two chunks.
//! It is kept in `<the name of the whole waveform>-part<c>.bin`, as the whole waveform is kept.

use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;

use base64::{engine::general_purpose::STANDARD, Engine as _};
use clavilux_model::{ChannelSource, Media, Time};
use serde_json::{json, Value};

use super::{
    cache_path, cached_channels, cached_wave, ceil, decode_into, key_of, mix_of, mix_picks,
    open_decoder, read_cache, save, stream_channels, Peaks, Shared, Wave, WaveJob, WaveSpec,
    MAX_PEAK_BYTES, RATE, WAVE_MAGIC,
};
use crate::rpc::Fault;
use crate::session::cannot_read;

/// The seconds of media that a chunk spans.
pub(super) const CHUNK_SECONDS: u64 = 300;

/// The bins of a chunk: [`CHUNK_SECONDS`] at [`RATE`] bins a second.
pub(super) const CHUNK_BINS: u64 = 30_000;

/// The most media that a waveform is made of in chunks: a thousand hours, so that its samples
/// are counted far within 64 bits at any rate of sound.
const MOST_SECONDS: i128 = 1000 * 3600;

/// The results of chunks that could not be kept in the cache, kept here instead, at most.
const MOST_KEPT: usize = 8;

/// The bins of a waveform that are asked for: `from`, and those after it before `to`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Bins {
    /// The first.
    pub from: u64,
    /// The one after the last.
    pub to: u64,
}

impl Bins {
    /// The bins that the params of `media.waveform` ask for: none where they name neither
    /// `from` nor `to`, for the whole waveform.
    ///
    /// # Errors
    /// They name one and not the other, or `to` is not after `from` (`-32602`, `range`).
    pub fn asked(from: Option<u64>, to: Option<u64>) -> Result<Option<Bins>, Fault> {
        match (from, to) {
            (None, None) => Ok(None),
            (Some(from), Some(to)) if from < to => Ok(Some(Bins { from, to })),
            _ => Err(
                Fault::params("from and to are both given, to after from, or neither is")
                    .with_data(json!({"reason": "range"})),
            ),
        }
    }
}

/// The chunks that a job makes, in order, of a waveform of `channels` channels (none where the
/// file must say how many).
#[derive(Clone, Debug)]
pub(super) struct Chunked {
    channels: Option<u16>,
    chunks: Vec<u64>,
}

/// The bins of a waveform of media of `duration`, at [`RATE`] a second, the last partial one
/// too.
pub(super) fn bins_of(duration: Time) -> u64 {
    u64::try_from(ceil(
        i128::from(duration.ticks) * i128::from(RATE),
        i128::from(duration.scale),
    ))
    .unwrap_or(0)
}

/// The bins of chunk `chunk` of a waveform of `total` bins.
pub(super) fn bins_of_chunk(chunk: u64, total: u64) -> Bins {
    let from = chunk * CHUNK_BINS;
    Bins {
        from,
        to: (from + CHUNK_BINS).min(total),
    }
}

/// The samples at `rate`, from media time zero, that chunk `chunk` spans of a sound of `frames`
/// samples: the first, and the one after the last.
pub(super) fn samples_of_chunk(chunk: u64, rate: u32, frames: u64) -> (u64, u64) {
    let each = CHUNK_SECONDS * u64::from(rate);
    (chunk * each, ((chunk + 1) * each).min(frames))
}

/// The name that chunk `chunk` of the waveform named `key` is kept by.
fn chunk_key(key: &str, chunk: u64) -> String {
    format!(
        "{}-part{chunk}.bin",
        key.strip_suffix(".bin").unwrap_or(key)
    )
}

/// The chunks that `bins` lie in.
fn chunks_of(bins: Bins) -> std::ops::Range<u64> {
    bins.from / CHUNK_BINS..bins.to.div_ceil(CHUNK_BINS)
}

/// The waveform of `bins` of the media, from the cache: the waveform of the whole file, where it
/// is kept, or the chunks; else `{"pending": true}` and the job that makes the chunks that are
/// not kept and that no job makes already.
#[allow(
    clippy::too_many_lines,
    reason = "the steps of the answer in order: the bins, the channels, the cache, the jobs"
)]
pub(super) fn answer(
    shared: Arc<Shared>,
    media: Media,
    stream: Option<usize>,
    mix: Option<Vec<ChannelSource>>,
    remix: Option<u16>,
    asked: Bins,
) -> Result<(Value, Option<WaveJob>), Fault> {
    let audio = media
        .facts
        .audio
        .as_ref()
        .ok_or_else(|| cannot_read(&media.path, "no_audio", "the media has no sound"))?;
    let duration = media.facts.duration;
    if i128::from(duration.ticks) > MOST_SECONDS * i128::from(duration.scale) {
        return Err(cannot_read(
            &media.path,
            "too_large",
            "the media is too long for a waveform",
        ));
    }
    let total = bins_of(duration);
    if asked.from >= total {
        return Err(
            Fault::params(format!("the waveform of the media has {total} bins"))
                .with_data(json!({"reason": "range", "bins": total})),
        );
    }
    let bins = Bins {
        from: asked.from,
        to: asked.to.min(total),
    };
    let key = key_of(&media, stream, mix.as_deref(), remix);
    let channels = match stream {
        None if mix.is_some() => Some(1),
        None => Some(remix.unwrap_or(audio.channels)),
        // The cache first, by the channels that its header says, so that the file is not
        // opened for a waveform made before (nor needed: it may be offline).
        Some(stream) => match kept_channels(&shared.project, &key, bins) {
            Some(channels) => Some(channels),
            None => stream_channels(&media, stream)?,
        },
    };
    if let Some(channels) = channels {
        let bytes = (bins.to - bins.from) * u64::from(channels) * 2;
        if bytes > MAX_PEAK_BYTES as u64 {
            return Err(cannot_read(
                &media.path,
                "too_large",
                "the waveform asked for exceeds one protocol message",
            ));
        }
    }
    if let Some(whole) = channels.and_then(|channels| {
        kept_whole(&shared.project, &key, &media, channels).map(|whole| (channels, whole))
    }) {
        return Ok((value(whole.0, bins, &whole.1, 0), None));
    }
    let chunks: Vec<u64> = chunks_of(bins).collect();
    let mut pieces: Vec<Option<Vec<u8>>> = chunks
        .iter()
        .map(|&chunk| {
            let span = bins_of_chunk(chunk, total);
            channels.and_then(|channels| kept_chunk(&shared.project, &key, chunk, span, channels))
        })
        .collect();
    // Without a cache, an absent source channel is refused now, before any job, as for the
    // whole waveform.
    if let Some(sources) = mix.as_ref().filter(|_| pieces.iter().any(Option::is_none)) {
        if let Ok(sounds) = clavilux_media::sounds(Path::new(&media.path)) {
            mix_picks(&sounds, sources)?;
        }
    }
    let mut jobs = shared
        .jobs
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A later error must not strand pending names without a job, nor consume earlier peaks.
    for (&chunk, piece) in chunks.iter().zip(&pieces) {
        if piece.is_some() {
            continue;
        }
        let name = chunk_key(&key, chunk);
        if let Some(index) = jobs
            .chunks
            .iter()
            .position(|(found, made)| found == &name && made.is_err())
        {
            let (_, failed) = jobs
                .chunks
                .remove(index)
                .expect("the failed chunk just found");
            failed?;
        }
    }
    let mut fresh = Vec::new();
    let mut used = Vec::new();
    for (&chunk, piece) in chunks.iter().zip(&mut pieces) {
        if piece.is_some() {
            continue;
        }
        let name = chunk_key(&key, chunk);
        // A chunk that was made but could not be kept is answered once, as the whole waveform
        // is.
        if let Some((_, Ok(wave))) = jobs.chunks.iter().find(|(found, _)| found == &name) {
            if channels == Some(wave.channels) {
                *piece = Some(wave.peaks.clone());
                used.push(name);
                continue;
            }
            jobs.chunks.retain(|(found, _)| found != &name);
        }
        if jobs.pending.insert(name) {
            fresh.push(chunk);
        }
    }
    if pieces.iter().all(Option::is_some) {
        jobs.chunks.retain(|(name, _)| !used.contains(name));
    }
    drop(jobs);
    if let Some(channels) = channels.filter(|_| pieces.iter().all(Option::is_some)) {
        let mut peaks = Vec::with_capacity(expected(bins, channels));
        for (&chunk, piece) in chunks.iter().zip(&pieces) {
            let kept = piece.as_deref().unwrap_or_default();
            take(
                &mut peaks,
                kept,
                bins_of_chunk(chunk, total),
                bins,
                channels,
            );
        }
        return Ok((value(channels, bins, &peaks, bins.from), None));
    }
    let job = (!fresh.is_empty()).then(|| WaveJob {
        shared,
        media,
        stream,
        mix,
        remix,
        key,
        spec: None,
        chunked: Some(Chunked {
            channels,
            chunks: fresh,
        }),
    });
    Ok((json!({"pending": true}), job))
}

/// The bytes of the peaks of `bins` of a waveform of `channels` channels.
fn expected(bins: Bins, channels: u16) -> usize {
    usize::try_from((bins.to - bins.from) * u64::from(channels) * 2).unwrap_or(usize::MAX)
}

/// Add to `peaks` those of `kept`, the peaks of the bins `span`, that `bins` asks for.
fn take(peaks: &mut Vec<u8>, kept: &[u8], span: Bins, bins: Bins, channels: u16) {
    let each = u64::from(channels) * 2;
    let from = bins.from.max(span.from) - span.from;
    let to = bins.to.min(span.to) - span.from;
    let at = |bin: u64| usize::try_from(bin * each).unwrap_or(usize::MAX);
    if let Some(taken) = kept.get(at(from)..at(to)) {
        peaks.extend_from_slice(taken);
    }
}

/// The answer of the peaks of `bins`, which `peaks` holds from the bin `first`.
fn value(channels: u16, bins: Bins, peaks: &[u8], first: u64) -> Value {
    let each = u64::from(channels) * 2;
    let at = |bin: u64| usize::try_from((bin - first) * each).unwrap_or(usize::MAX);
    let taken = peaks.get(at(bins.from)..at(bins.to)).unwrap_or_default();
    json!({
        "rate": RATE,
        "channels": channels,
        "from": bins.from,
        "to": bins.to,
        "peaks": STANDARD.encode(taken),
    })
}

/// The channels that the header of a kept waveform of `key` says: of the whole file, or of the
/// first chunk of `bins`.
fn kept_channels(project: &Path, key: &str, bins: Bins) -> Option<u16> {
    let first = chunk_key(key, bins.from / CHUNK_BINS);
    let found = [key, first.as_str()]
        .into_iter()
        .find_map(|name| cached_channels(&cache_path(project, "waveforms", name)?));
    found
}

/// The waveform of the whole file, where it is kept and fits one message.
fn kept_whole(project: &Path, key: &str, media: &Media, channels: u16) -> Option<Vec<u8>> {
    let spec = WaveSpec::new(media, channels).ok()?;
    Some(cached_wave(&cache_path(project, "waveforms", key)?, &spec)?.peaks)
}

/// The peaks of chunk `chunk`, the bins `span`, where they are kept, whole and of `channels`
/// channels.
fn kept_chunk(project: &Path, key: &str, chunk: u64, span: Bins, channels: u16) -> Option<Vec<u8>> {
    let header = WAVE_MAGIC.len() + 2;
    let bytes = expected(span, channels);
    let path = cache_path(project, "waveforms", &chunk_key(key, chunk))?;
    let kept = read_cache(&path, header + bytes)?;
    let whole = kept.len() == header + bytes
        && kept.starts_with(WAVE_MAGIC)
        && u16::from_le_bytes([kept[header - 2], kept[header - 1]]) == channels
        && kept[header..]
            .as_chunks::<2>()
            .0
            .iter()
            .all(|pair| pair[0].cast_signed() <= pair[1].cast_signed());
    whole.then(|| kept[header..].to_vec())
}

/// Make the chunks of the job, in order, keep each in the cache, and tell of each as it is done.
pub(super) fn make(job: &WaveJob, chunked: &Chunked) {
    let shared = &job.shared;
    let total = bins_of(job.media.facts.duration);
    for &chunk in &chunked.chunks {
        let name = chunk_key(&job.key, chunk);
        if shared.stopped.load(Ordering::Acquire) {
            let mut jobs = shared
                .jobs
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            jobs.pending.remove(&name);
            continue;
        }
        let result = make_chunk(job, chunked.channels, chunk);
        let saved = result.as_ref().is_ok_and(|wave| {
            cache_path(&shared.project, "waveforms", &name).is_some_and(|path| {
                let mut bytes = Vec::with_capacity(WAVE_MAGIC.len() + 2 + wave.peaks.len());
                bytes.extend_from_slice(WAVE_MAGIC);
                bytes.extend_from_slice(&wave.channels.to_le_bytes());
                bytes.extend_from_slice(&wave.peaks);
                save(&path, &bytes)
            })
        });
        let mut jobs = shared
            .jobs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        jobs.pending.remove(&name);
        if !saved {
            jobs.chunks.push_back((name, result));
            while jobs.chunks.len() > MOST_KEPT {
                jobs.chunks.pop_front();
            }
        }
        drop(jobs);
        if !shared.stopped.load(Ordering::Acquire) {
            let span = bins_of_chunk(chunk, total);
            (shared.notify)(
                &job.media,
                job.stream,
                job.mix.as_deref(),
                job.remix,
                Some((span.from, span.to)),
            );
        }
    }
}

/// Chunk `chunk` of the waveform of the job, of `channels` channels (where none, as many as the
/// file has).
fn make_chunk(job: &WaveJob, channels: Option<u16>, chunk: u64) -> Result<Wave, Fault> {
    let media = &job.media;
    if let Some(sources) = &job.mix {
        return mix_of(media, sources, Some(chunk), &job.shared.stopped);
    }
    let decoder = open_decoder(media, job.stream, job.remix)?;
    let format = decoder.format();
    let channels = channels.unwrap_or(format.channels);
    let peaks = Peaks::chunk(media.facts.duration, channels, format.rate, chunk);
    decode_into(
        media,
        job.stream,
        decoder,
        channels,
        peaks,
        &job.shared.stopped,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_chunk_is_its_seconds_of_bins_and_its_first_sample_is_the_first_of_its_first_bin() {
        assert_eq!(CHUNK_BINS, CHUNK_SECONDS * u64::from(RATE));
        for rate in [8000, 44_100, 48_000, 96_000] {
            let (first, end) = samples_of_chunk(3, rate, u64::MAX);
            assert_eq!(first * u64::from(RATE) / u64::from(rate), 3 * CHUNK_BINS);
            assert_eq!(
                (end - 1) * u64::from(RATE) / u64::from(rate),
                4 * CHUNK_BINS - 1
            );
        }
        assert_eq!(
            bins_of_chunk(2, 70_000),
            Bins {
                from: 60_000,
                to: 70_000
            }
        );
        assert_eq!(
            samples_of_chunk(2, 48_000, 30_000_000),
            (28_800_000, 30_000_000)
        );
    }

    #[test]
    fn the_chunks_of_bins_are_those_that_hold_any_of_them() {
        let bins = |from, to| Bins { from, to };
        assert_eq!(chunks_of(bins(0, 1)), 0..1);
        assert_eq!(chunks_of(bins(0, CHUNK_BINS)), 0..1);
        assert_eq!(chunks_of(bins(CHUNK_BINS - 1, CHUNK_BINS + 1)), 0..2);
        assert_eq!(chunks_of(bins(2 * CHUNK_BINS, 2 * CHUNK_BINS + 5)), 2..3);
    }

    #[test]
    fn bins_are_asked_for_by_both_ends_or_by_neither() {
        assert_eq!(Bins::asked(None, None).unwrap(), None);
        assert_eq!(
            Bins::asked(Some(3), Some(9)).unwrap(),
            Some(Bins { from: 3, to: 9 })
        );
        for (from, to) in [
            (Some(3), None),
            (None, Some(9)),
            (Some(9), Some(9)),
            (Some(9), Some(3)),
        ] {
            let refused = Bins::asked(from, to).unwrap_err();
            assert_eq!(refused.data.unwrap()["reason"], "range");
        }
    }

    #[test]
    fn what_is_taken_of_the_chunks_is_the_bins_asked_for_in_order() {
        // Two channels: four bytes a bin. Chunks of 3 bins stand in for chunks of CHUNK_BINS.
        let first: Vec<u8> = (0..12).collect();
        let second: Vec<u8> = (12..24).collect();
        let bins = Bins { from: 1, to: 5 };
        let mut peaks = Vec::new();
        take(&mut peaks, &first, Bins { from: 0, to: 3 }, bins, 2);
        take(&mut peaks, &second, Bins { from: 3, to: 6 }, bins, 2);
        assert_eq!(peaks, (4..20).collect::<Vec<u8>>());
        let answered = value(2, bins, &peaks, bins.from);
        assert_eq!(answered["from"], 1);
        assert_eq!(answered["to"], 5);
        assert_eq!(answered["peaks"], STANDARD.encode(&peaks));
        // From the waveform of the whole file, the bins asked for alone.
        let whole: Vec<u8> = (0..24).collect();
        assert_eq!(
            value(2, bins, &whole, 0)["peaks"],
            STANDARD.encode(&whole[4..20])
        );
    }

    #[test]
    fn a_chunk_is_kept_beside_the_whole_waveform_by_a_name_of_its_own() {
        assert_eq!(
            chunk_key("m1-0123456789ab.bin", 0),
            "m1-0123456789ab-part0.bin"
        );
        assert_eq!(
            chunk_key("m1-0123456789ab-s1.bin", 7),
            "m1-0123456789ab-s1-part7.bin"
        );
    }

    #[test]
    fn a_kept_chunk_is_read_only_whole_of_its_channels_and_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let span = Bins { from: 0, to: 2 };
        let name = chunk_key("m1.bin", 0);
        let path = cache_path(dir.path(), "waveforms", &name).unwrap();
        let write = |channels: u16, peaks: &[u8]| {
            let mut bytes = WAVE_MAGIC.to_vec();
            bytes.extend_from_slice(&channels.to_le_bytes());
            bytes.extend_from_slice(peaks);
            std::fs::write(&path, bytes).unwrap();
        };
        write(1, &[0xff, 1, 0, 2]);
        assert_eq!(
            kept_chunk(dir.path(), "m1.bin", 0, span, 1),
            Some(vec![0xff, 1, 0, 2])
        );
        assert_eq!(kept_chunk(dir.path(), "m1.bin", 0, span, 2), None);
        write(1, &[0xff, 1, 0]);
        assert_eq!(kept_chunk(dir.path(), "m1.bin", 0, span, 1), None);
        write(1, &[1, 0xff, 0, 2]);
        assert_eq!(kept_chunk(dir.path(), "m1.bin", 0, span, 1), None);
    }
}

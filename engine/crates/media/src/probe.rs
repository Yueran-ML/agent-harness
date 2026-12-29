//! What a file holds: how long it lasts, its picture and its sound.

use std::io::Read as _;
use std::path::Path;

use clavilux_model::project::LONGEST_REEL;
use clavilux_model::{
    AudioFacts, AudioStream, ColorFacts, Facts, Rate, Time, Timecode, VideoFacts,
};
use ff::format::context::Input;
use ff::format::stream::{Disposition, Stream};
use ff::media::Type;
use ffmpeg_next as ff;

use crate::raw::{self, Registry, Route};
use crate::{color, ffi, timing, Hardware, MediaError, VideoDecoder};

/// What a file holds, as libav finds it, or, of camera raw, as the source that reads it says
/// ([`crate::raw`]). This blocks.
///
/// - A file whose extension a source of camera raw claims (a plugin that is installed) is read
///   by that source, and one of a format of camera raw that is known to be read by a plugin that
///   cannot be used ([`raw::KNOWN_RAW`]: `.braw`) is refused by the name of that plugin
///   ([`MediaError::NeedsPlugin`]); libav is given neither, here or wherever else a file is
///   opened. The facts of camera raw are those of [`raw::RawFacts::facts`]: its picture at its
///   whole size, the codec that its source names (`braw`), and no colours, which are those that
///   it is developed to.
/// - A file whose picture is `ProRes` RAW (`prores_raw`, whatever its name) is opened by libav,
///   and its facts are those of its source ([`crate::prores_raw`]): the picture of the size left
///   of the crop of its first frame, in 16 bits, its sound and its timecode as libav reads them.
///   Where that source cannot be used (switched off, or a libav before FFmpeg 9) it is refused
///   as a file whose plugin cannot be used is ([`MediaError::NeedsPlugin`]).
/// - The picture is the best stream of pictures that is not the cover of an album, and the
///   sound the best stream of sound that libav can decode, as libav ranks them. The facts of the
///   sound name the layout of its channels where the file gives one, and list every stream of
///   sound that libav can decode, as [`sounds`] does.
/// - Its duration is that of the picture if it has one, else that of the sound, in the time
///   base of that stream, from the start of the stream (see the crate's doc). Where the file
///   does not say how long the stream lasts, as Matroska does not, the end of the stream is
///   read from its last packets: the end of the last of them, from the start of the stream.
/// - The width and height of the picture are as they are stored, before it is turned; its rate
///   is as the crate's doc says; its bits are those of luma; its codec is named as ffprobe
///   names it (`h264`, `hevc`, `prores`); its rotation is how far it is turned clockwise to be
///   shown upright, from its display matrix, to the nearest of 0, 90, 180 and 270. A display
///   matrix that mirrors the picture is read as a mirror left to right and a turn: the turn
///   is kept, and the mirror is not, so that a video is shown as it was before stills were
///   mirrored. (The editing of Python keeps the turn as ffprobe gives it, counterclockwise: its
///   90 is 270 here.)
/// - A still of PNG, JPEG, WebP or TIFF is turned and mirrored as its EXIF orientation says
///   ([`VideoFacts::mirror`]); one whose EXIF says none is as it is stored.
/// - An image of HEIF or AVIF ([`crate::photo`]) is a still too: its width and height are those
///   of the picture that it shows, all of its grid where it is cut into tiles (not those of the
///   one tile that is its best stream), and it is turned and mirrored as its `irot` and `imir`
///   say (which libav gives as a display matrix), the mirror kept.
/// - What it says of its colours is read from the parameters of its stream; for a picture of
///   PQ or HLG whose stream lacks the mastering display or the light levels, its first frame is
///   decoded on the processor for them too (see [`crate::Decoded::color`]).
/// - The timecode of its first frame is what the file says of it in a `timecode` tag, as
///   ffprobe shows it: that of its picture (which the demuxer of `QuickTime` and MP4 copies
///   there from the `tmcd` track of the picture, and that of MXF takes from its source
///   package), else that of the first other stream that has one (a `tmcd` track that no
///   picture names), else that of the container (the material package of MXF). It is counted
///   in frames at the rate of the picture, dropping frames where it is written with a `;` at a
///   rate that does ([`Timecode::parse`]). A file without a picture, a still, and a file that
///   says none have none.
/// - The name of its reel is its `reel_name` tag, sought in the same order: `QuickTime` keeps
///   it in the `tmcd` track, and MXF in its source package (the name of the tape). It is
///   trimmed, and cut to the characters that the model keeps; a file that says none, or an
///   empty one, has none.
/// - The time reference of a file of sound alone is what the `bext` chunk of a Broadcast Wave
///   file says ([`Facts::time_reference`]): how many samples after midnight its first sample
///   was taken, which libav gives as the tag `time_reference`, counted at the rate of its
///   sound. One that is no time of the day (a day of samples or more) is read as none; one of
///   nought is midnight, which is what a program that knows no time writes too. A file with a
///   picture has none: it has a timecode.
///
/// # Errors
/// The path is not UTF-8; the file is not there, cannot be read, or is not media of the formats
/// of [`DEMUXERS`]; it holds neither picture nor sound; or what it holds cannot be used: a
/// picture that this build of libav cannot decode, no duration, a picture without a size or a
/// rate. Of camera raw: the plugin that reads it cannot be used, or failed
/// ([`MediaError::Plugin`]), or says of the file what cannot be.
pub fn probe(path: &Path) -> Result<Facts, MediaError> {
    probe_in(raw::shared(), path)
}

/// As [`probe`], with the sources of camera raw of `registry` in place of those of the process
/// ([`raw::shared`]).
///
/// # Errors
/// As [`probe`].
pub fn probe_in(registry: &Registry, path: &Path) -> Result<Facts, MediaError> {
    probe_reporting(registry, path, &mut Vec::new())
}

/// Probe once, collecting import warnings without changing the saved project schema.
///
/// # Errors
/// As for [`probe_in`].
pub fn probe_reporting(
    registry: &Registry,
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Facts, MediaError> {
    let route = registry.route(path);
    if matches!(route, Route::Libav) {
        return probe_libav(registry, path, warnings);
    }
    // What is not there is not there, whatever would read it.
    checked(path)?;
    if !std::fs::metadata(path)?.is_file() {
        return Err(crate::identity::not_a_file());
    }
    match route {
        Route::Raw(source) => Ok(source.probe(path)?.facts),
        Route::Needs(known, problem) => Err(raw::needed(known, problem)),
        Route::Libav => probe_libav(registry, path, warnings),
    }
}

/// What a file that libav opens holds: of `ProRes` RAW ([`crate::prores_raw`]), what its source
/// says, or the refusal of `registry` where that source cannot be used (switched off, or a libav
/// before FFmpeg 9, whose decoder cannot be developed from); of any other, as libav finds it.
fn probe_libav(
    registry: &Registry,
    path: &Path,
    warnings: &mut Vec<String>,
) -> Result<Facts, MediaError> {
    let input = open(path)?;
    let codec = video_stream(&input)?
        .and_then(|index| input.stream(index))
        .map(|stream| stream.parameters().id());
    if codec == Some(ff::codec::Id::PRORES_RAW) {
        drop(input);
        return match registry.route_media(path, Some(crate::prores_raw::CODEC)) {
            Route::Raw(source) => Ok(source.probe(path)?.facts),
            Route::Needs(known, problem) => Err(raw::needed(known, problem)),
            Route::Libav => libav_facts(path),
        };
    }
    if let Some(video) = video_stream(&input)?.and_then(|index| input.stream(index)) {
        let info = ffi::parameters(&video);
        let (width, height) = info.pixel_aspect;
        if width > 0 && height > 0 && width != height {
            warnings.push(format!("pixel_aspect:{width}/{height}"));
        }
        if info.interlaced {
            warnings.push("interlaced".into());
        }
    }
    if let Some(stream) = input.streams().find(|stream| {
        stream.parameters().medium() == Type::Audio
            && ff::decoder::find(stream.parameters().id()).is_none()
    }) {
        let codec = stream.parameters().id().name();
        if codec != "none" {
            warnings.push(format!("audio_codec:{codec}"));
        }
    }
    let still_profile = if crate::photo::still_heif(path).is_some() {
        let grid = crate::photo::heif_shown(&input)?;
        if input.streams().any(|stream| {
            stream.parameters().medium() == Type::Video
                && !grid.tiles.iter().any(|tile| tile.0 == stream.index())
                && !stream
                    .disposition()
                    .contains(ff::format::stream::Disposition::ATTACHED_PIC)
        }) {
            warnings.push("heif_auxiliary".into());
        }
        grid.attached.icc
    } else if is_still(&input) {
        raster_profile(path)
    } else {
        None
    };
    let mut facts = facts_of(input, path)?;
    if let Some(profile) = still_profile {
        if let Some((color, primaries)) = facts
            .video
            .as_mut()
            .and_then(|video| video.color.as_mut())
            .zip(profile_primaries(&profile))
        {
            color.primaries = primaries;
            color.transfer = 13;
        } else {
            warnings.push("still_icc".into());
        }
    }
    Ok(facts)
}

// Read metadata without allocating a second decoded image at import.
fn raster_profile(path: &Path) -> Option<Vec<u8>> {
    use image::ImageDecoder as _;
    let reader = image::ImageReader::open(path)
        .ok()?
        .with_guessed_format()
        .ok()?;
    let mut decoder = reader.into_decoder().ok()?;
    decoder
        .icc_profile()
        .ok()?
        .filter(|bytes| !bytes.is_empty())
}

// Only label profiles with a matching transfer and gamut in the timeline model.
// Adobe RGB and custom profiles are still honoured in the photo editor.
fn profile_primaries(bytes: &[u8]) -> Option<u8> {
    use moxcms::{ColorProfile, ProfileText};
    let profile = ColorProfile::new_from_slice(bytes).ok()?;
    let name = match profile.description? {
        ProfileText::PlainString(name) => name,
        ProfileText::Localizable(names) => names.into_iter().next()?.value,
        ProfileText::Description(name) => name.ascii_string,
    };
    match name.trim_matches([' ', '\0']).to_ascii_lowercase().as_str() {
        "display p3" | "display-p3" => Some(12),
        "srgb" | "srgb iec61966-2.1" | "srgb iec61966-2-1" => Some(1),
        _ => None,
    }
}

/// What a file holds, as libav finds it, whatever reads its picture: the facts that the source of
/// `ProRes` RAW starts from.
pub(crate) fn libav_facts(path: &Path) -> Result<Facts, MediaError> {
    facts_of(open(path)?, path)
}

/// What a file that libav opened (`input`, of the file at `path`) holds, as libav finds it.
fn facts_of(mut input: Input, path: &Path) -> Result<Facts, MediaError> {
    let video = video_stream(&input)?;
    let audio = sound_stream(&input);
    let timed = video.or(audio).ok_or_else(|| {
        input
            .streams()
            .find(|stream| stream.parameters().medium() == Type::Audio)
            .map_or(MediaError::NoStreams, |stream| {
                MediaError::Unsupported(format!(
                    "no decoder for audio codec {}",
                    stream.parameters().id().name()
                ))
            })
    })?;
    let stream_of = |index: usize| input.stream(index).ok_or(MediaError::NoStreams);
    let picture_at = video;
    let mut video = video
        .map(|index| picture(&stream_of(index)?, path))
        .transpose()?;
    if let Some(video) = &mut video {
        video.still = is_still(&input);
        if let Some(orientation) = still_orientation(&input, path) {
            video.rotation = orientation.rotation();
            video.mirror = orientation.mirror();
        }
        if crate::photo::still_heif(path).is_some() {
            let shown = crate::photo::heif_shown(&input)?;
            let [_, _, width, height] = shown.shown;
            if width == 0 || height == 0 {
                return Err(MediaError::Unsupported("its picture has no size".into()));
            }
            let orientation = shown
                .attached
                .matrix
                .as_ref()
                .and_then(crate::photo::Orientation::of_display_matrix)
                .unwrap_or_default();
            video.still = true;
            video.width = width;
            video.height = height;
            video.rotation = orientation.rotation();
            video.mirror = orientation.mirror();
        }
    }
    let audio = audio
        .map(|index| sound_facts(&input, &stream_of(index)?))
        .transpose()?;
    if let Some(video) = &mut video {
        video.color = video
            .color
            .take()
            .map(|stream| from_first_frame(path, stream));
    }
    let duration = duration(&mut input, timed, video.as_ref().map(|video| video.rate))?;
    let timecode = video
        .as_ref()
        .filter(|video| !video.still)
        .and_then(|video| Timecode::parse(&tag(&input, picture_at, "timecode")?, video.rate));
    let reel = tag(&input, picture_at, "reel_name").and_then(|name| reel_of(&name));
    let mut facts = Facts {
        duration,
        video,
        audio,
        timecode,
        reel,
        time_reference: None,
    };
    facts.time_reference =
        tag(&input, picture_at, "time_reference").and_then(|said| time_reference_of(&said, &facts));
    Ok(facts)
}

/// What a file says in the tag `name`: its picture (the stream `picture`), else the first of
/// its other streams that has the tag, else the container.
fn tag(input: &Input, picture: Option<usize>, name: &str) -> Option<String> {
    let of_stream = |stream: Stream| stream.metadata().get(name).map(str::to_owned);
    picture
        .and_then(|index| input.stream(index))
        .and_then(of_stream)
        .or_else(|| {
            input
                .streams()
                .filter(|stream| Some(stream.index()) != picture)
                .find_map(of_stream)
        })
        .or_else(|| input.metadata().get(name).map(str::to_owned))
}

/// The name of a reel as the model keeps it: trimmed, without the characters that are not
/// shown, and no longer than [`LONGEST_REEL`] characters; none where nothing is left.
fn reel_of(name: &str) -> Option<String> {
    let kept: String = name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(LONGEST_REEL)
        .collect();
    let kept = kept.trim();
    (!kept.is_empty()).then(|| kept.to_owned())
}

/// The time reference that a Broadcast Wave file says as `said`, a count of samples after
/// midnight in decimal, of media of `facts`: at the rate of its sound. None where it is no
/// number, or no time reference that such media may have ([`Facts::time_reference_fits`]):
/// media with a picture, or a count of a day or more.
fn time_reference_of(said: &str, facts: &Facts) -> Option<Time> {
    let reference = Time {
        ticks: said.trim().parse().ok()?,
        scale: facts.audio.as_ref()?.rate,
    };
    facts.time_reference_fits(reference).then_some(reference)
}

/// When a Broadcast Wave file says that it was made: what its `bext` chunk holds besides the
/// description of the recording.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Origination {
    /// The day, as the file writes it: `yyyy-mm-dd` by the standard (EBU Tech 3285), though
    /// recorders write other separators.
    pub date: Option<String>,
    /// The time of the day, as the file writes it: `hh:mm:ss` by the standard.
    pub time: Option<String>,
    /// How many samples after midnight its first sample was taken, whatever the number: the
    /// facts of the file keep it only where it is a time of the day ([`probe`]).
    pub time_reference: Option<u64>,
}

/// When a file says that it was made, where it is a Broadcast Wave file: by the day, two
/// recordings whose time references are alike are told apart. They are the tags of libav
/// `time_reference`, `origination_date` and `origination_time`, the last two of which its
/// demuxer of WAV gives as `date` and `creation_time`. Each is none where the file does not
/// say it, and all are of a file that says no time reference, which is not a Broadcast Wave
/// file: the day that a file of another kind was made is not told here. This blocks, and
/// reads only the head of the file.
///
/// # Errors
/// The file cannot be opened (as [`probe`]).
pub fn origination(path: &Path) -> Result<Origination, MediaError> {
    let input = open(path)?;
    let said = |name: &str| {
        tag(&input, None, name)
            .map(|said| said.trim().to_owned())
            .filter(|said| !said.is_empty())
    };
    let Some(reference) = said("time_reference") else {
        return Ok(Origination::default());
    };
    Ok(Origination {
        date: said("origination_date").or_else(|| said("date")),
        time: said("origination_time").or_else(|| said("creation_time")),
        time_reference: reference.parse().ok(),
    })
}

/// A stream of sound of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SoundStream {
    /// Its index among all the streams of the file, as libav and the `ffmpeg` of the command
    /// line number them, which [`crate::AudioDecoder::open_stream`] takes.
    pub index: usize,
    /// How many channels it has.
    pub channels: u16,
    /// The name that libav gives the layout of its channels (`mono`, `stereo`, `2.1`, `5.1`,
    /// `5.1(side)`), whose order [`crate::AudioDecoder::open_unmixed`] gives them in; none
    /// where the file says only how many channels there are (then they are in the default
    /// order of libav for as many).
    pub layout: Option<String>,
    /// Its samples a second.
    pub rate: u32,
    /// The name of its codec, as ffprobe names it.
    pub codec: String,
}

/// The streams of sound of a file that this build of libav can decode.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sounds {
    /// The index of the best of them, as libav ranks them: the sound of [`probe`] and of
    /// [`crate::AudioDecoder::open`]. None where there are none.
    pub best: Option<usize>,
    /// Every one of them, in the order of their indices.
    pub streams: Vec<SoundStream>,
}

/// The streams of sound of a file, each with its channels and their layout, for a file whose
/// several streams of sound each hold a microphone of its own, as cameras write them. This
/// blocks, and reads only the head of the file.
///
/// # Errors
/// The file cannot be opened (as [`probe`]).
pub fn sounds(path: &Path) -> Result<Sounds, MediaError> {
    // Of camera raw, its one stream, as its source says it.
    if let Some(source) = crate::raw_audio::source_of(path) {
        return Ok(crate::raw_audio::sounds_of(&source.probe_sound(path)?));
    }
    let input = open(path)?;
    Ok(Sounds {
        best: sound_stream(&input),
        streams: sound_streams(&input),
    })
}

/// The streams of sound of an open file that libav can decode, in the order of their indices.
fn sound_streams(input: &Input) -> Vec<SoundStream> {
    let mut streams = Vec::new();
    for found in input.streams() {
        if decodable_sound(input, found.index()).is_none() {
            continue;
        }
        // A stream that says no rate or no channels is passed over, as one that cannot be
        // decoded is: the others are listed still.
        let Ok(facts) = sound(&found) else {
            continue;
        };
        streams.push(SoundStream {
            index: found.index(),
            channels: facts.channels,
            layout: ffi::sound_layout(&found),
            rate: facts.rate,
            codec: facts.codec,
        });
    }
    streams
}

/// The facts of the sound of a file whose best stream of sound is `best`: those of that stream,
/// with the layout of its channels, and every stream of sound of the file that libav can
/// decode (see [`sounds`]). A stream whose number does not fit the model is left out.
fn sound_facts(input: &Input, best: &Stream) -> Result<AudioFacts, MediaError> {
    let mut facts = sound(best)?;
    facts.layout = ffi::sound_layout(best);
    let streams: Vec<AudioStream> = sound_streams(input)
        .into_iter()
        .filter_map(|stream| {
            Some(AudioStream {
                index: u32::try_from(stream.index).ok()?,
                channels: stream.channels,
                layout: stream.layout,
            })
        })
        .collect();
    facts.streams = Some(streams);
    Ok(facts)
}

/// The index of the sound of a file: the best stream of sound that this build of libav can
/// decode, as libav ranks them.
pub(crate) fn sound_stream(input: &Input) -> Option<usize> {
    input
        .streams()
        .best(Type::Audio)
        .filter(|stream| {
            ff::decoder::find(stream.parameters().id()).is_some() && sound(stream).is_ok()
        })
        .map(|stream| stream.index())
        .or_else(|| sound_streams(input).first().map(|stream| stream.index))
}

/// `index`, if it is the index of a stream of sound of a file that this build of libav can
/// decode.
pub(crate) fn decodable_sound(input: &Input, index: usize) -> Option<usize> {
    input
        .stream(index)
        .filter(|stream| {
            stream.parameters().medium() == Type::Audio
                && ff::decoder::find(stream.parameters().id()).is_some()
        })
        .map(|stream| stream.index())
}

/// How the frames of a picture are coded, as its first packets show: whether each is a key frame,
/// and whether frames are reordered (B-frames).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Gop {
    /// The index of the stream of the picture in the file, as libav and the `ffmpeg` of the
    /// command line number it.
    pub stream: usize,
    /// How many packets of the picture were read.
    pub packets: u64,
    /// How many of them are key frames.
    pub keys: u64,
    /// Whether frames are reordered: the stream says that a frame is shown after one decoded
    /// later (`video_delay`), or a packet is shown before one that was decoded before it.
    pub b_frames: bool,
}

impl Gop {
    /// Whether every packet read is a key frame: any frame is decoded alone.
    #[must_use]
    pub fn all_intra(&self) -> bool {
        self.packets > 0 && self.keys == self.packets
    }
}

/// How the frames of the picture of a file are coded, from its first `most` packets (all of them
/// where it has fewer). This blocks, and reads only as much of the file as those packets take.
///
/// # Errors
/// The file cannot be opened (as [`probe`]), or it has no picture.
pub fn gop(path: &Path, most: u64) -> Result<Gop, MediaError> {
    let mut input = open(path)?;
    let stream = video_stream(&input)?.ok_or(MediaError::NoVideo)?;
    let delay = {
        let found = input.stream(stream).ok_or(MediaError::NoVideo)?;
        ffi::parameters(&found).video_delay > 0
    };
    ffi::discard_others(&mut input, stream);
    let mut gop = Gop {
        stream,
        packets: 0,
        keys: 0,
        b_frames: delay,
    };
    let mut latest: Option<i64> = None;
    while gop.packets < most {
        let mut packet = ff::Packet::empty();
        match packet.read(&mut input) {
            Ok(()) if packet.stream() == stream => {
                gop.packets += 1;
                gop.keys += u64::from(packet.is_key());
                if let Some(pts) = packet.pts() {
                    gop.b_frames |= latest.is_some_and(|latest| pts < latest);
                    latest = Some(latest.map_or(pts, |latest| latest.max(pts)));
                }
            }
            Ok(()) => {}
            Err(ff::Error::Eof) => break,
            Err(error) => return Err(MediaError::Read(error.to_string())),
        }
    }
    Ok(gop)
}

/// How far before the end of a file [`frame_numbers`] reads its last packets, in microseconds.
const FRAME_NUMBERS_TAIL: i64 = 3_000_000;

/// The numbers of the first `count` frames of the picture of a file and of its last `count`, at
/// `rate`, as a decoder that numbers its frames at that rate numbers them (see the crate's doc):
/// from the timestamps of its packets, without decoding. Packets that are dropped once decoded
/// (before the start of an edit list) are not counted. So two files whose frames are numbered
/// alike, as a proxy's are its media's, give the same numbers. This blocks, and reads the start
/// and the last few seconds of the file.
///
/// # Errors
/// The file cannot be opened (as [`probe`]), or it has no picture.
pub fn frame_numbers(
    path: &Path,
    rate: Rate,
    count: usize,
) -> Result<(Vec<i64>, Vec<i64>), MediaError> {
    let mut input = open(path)?;
    let index = video_stream(&input)?.ok_or(MediaError::NoVideo)?;
    let (base, start, total) = {
        let stream = input.stream(index).ok_or(MediaError::NoVideo)?;
        let start = Some(stream.start_time()).filter(|&start| start != ff::ffi::AV_NOPTS_VALUE);
        (base(&stream)?, start, input.duration())
    };
    ffi::discard_others(&mut input, index);
    // The timestamps of the packets shown, from where the demuxer is to the end, or until
    // `most` were read.
    let read = |input: &mut Input, most: usize| {
        let mut times = Vec::new();
        let mut packets = 0;
        while packets < most {
            let mut packet = ff::Packet::empty();
            match packet.read(input) {
                Ok(()) if packet.stream() == index => {
                    packets += 1;
                    if let Some(pts) = packet.pts().filter(|_| !ffi::discarded(&packet)) {
                        times.push(pts);
                    }
                }
                Ok(()) => {}
                Err(_) => break,
            }
        }
        times.sort_unstable();
        times
    };
    let mut first = read(&mut input, 4 * count + 16);
    let origin = start.or_else(|| first.first().copied()).unwrap_or(0);
    let timing = timing::Timing { base, rate, origin };
    first.truncate(count);
    // The last packets: from a few seconds before the end, or from where it is where it cannot
    // seek.
    if total > 0 {
        let (num, den) = base;
        let near_end = i128::from(total - FRAME_NUMBERS_TAIL).max(0) * i128::from(den)
            / (i128::from(num) * i128::from(ff::ffi::AV_TIME_BASE));
        let near_end = origin.saturating_add(i64::try_from(near_end).unwrap_or(0));
        let _ = ffi::seek(&mut input, index, near_end, true);
    }
    let mut last = read(&mut input, usize::MAX);
    let keep = last.len().saturating_sub(count);
    last.drain(..keep);
    let number = |times: Vec<i64>| {
        times
            .into_iter()
            .map(|time| timing.frame_of(time))
            .collect()
    };
    Ok((number(first), number(last)))
}

/// How many frames the picture of a file has, where its index says so without reading it: in
/// MP4 and `QuickTime`, whose index lists every frame when the file is opened, those that are
/// kept once decoded (not those before the start of an edit list). None for the other formats,
/// and for a file of fragments, whose index grows as it is read (it lists fewer frames than its
/// header counts). The number of frames is not the number of the frame after the last: a frame
/// that comes late leaves a number that no frame has, as a phone that drops a frame does, and
/// the frame before it is shown there (see the crate's doc).
///
/// # Errors
/// The file cannot be opened (as [`probe`]), or it has no picture.
pub fn frame_count(path: &Path) -> Result<Option<u64>, MediaError> {
    let input = open(path)?;
    let index = video_stream(&input)?.ok_or(MediaError::NoVideo)?;
    if !input.format().name().split(',').any(|name| name == "mov") {
        return Ok(None);
    }
    let stream = input.stream(index).ok_or(MediaError::NoVideo)?;
    let counted = u64::try_from(stream.frames()).unwrap_or(0);
    let listed = u64::try_from(ffi::index_entries(&input, index)).unwrap_or(0);
    if counted == 0 || listed != counted {
        return Ok(None);
    }
    Ok(Some(ffi::kept_index_entries(&input, index)))
}

/// The demuxers of libav that a file may be read with: those of the editing of Python
/// (`clavilux.video.media.DEMUXERS`), and what that list lacks: MPEG-PS (`mpeg`, of DVDs and
/// cameras), MXF (`mxf`, of broadcast and cinema cameras: `OP1a`, and `OP-Atom`, whose essence is
/// in the file read), and stills of TIFF and `OpenEXR` (`tiff_pipe`, `exr_pipe`, a picture each,
/// as PNG). It is a list of what may be read, not of what may not: a list of other files, such as
/// an HLS playlist or a list of `concat`, is of none of them, so that libav opens no file that
/// such a list names (and an `image2` pattern names no others); nor is text, which the demuxers
/// of pictures drawn in text would take for one. None of these opens another file or address:
/// MXF reads the essence of its own file only, and only `file:` may be opened at all.
pub const DEMUXERS: [&str; 16] = [
    "mov",
    "matroska",
    "avi",
    "mpegts",
    "mpeg",
    "mxf",
    "wav",
    "mp3",
    "flac",
    "ogg",
    "aac",
    "png_pipe",
    "jpeg_pipe",
    "webp_pipe",
    "tiff_pipe",
    "exr_pipe",
];

/// Refuse a path that a project cannot hold, or that libav cannot be given.
pub(crate) fn checked(path: &Path) -> Result<&str, MediaError> {
    let text = path.to_str().ok_or(MediaError::NotUtf8)?;
    if text.contains('\0') {
        return Err(MediaError::NotUtf8);
    }
    Ok(text)
}

/// Open a file with libav, as a file and never as anything else that libav can open.
pub(crate) fn open(path: &Path) -> Result<Input, MediaError> {
    crate::init();
    checked(path)?;
    if !std::fs::metadata(path)?.is_file() {
        return Err(crate::identity::not_a_file());
    }
    // Camera raw is not libav's to open, whoever asks: the container of some of it is one that
    // libav reads, and what is in it is not.
    match raw::shared().route(path) {
        Route::Libav => {}
        Route::Raw(source) => {
            return Err(MediaError::Unsupported(format!(
                "it is camera raw, which {} reads, and not libav",
                source.name()
            )));
        }
        Route::Needs(known, problem) => return Err(raw::needed(known, problem)),
    }
    // A path is given to libav as a URL of the file protocol, and no other protocol may be
    // used: so that no name is taken for another protocol (`concat:`, `http:`), and no
    // playlist in the file reaches beyond the files of this computer.
    let full = std::path::absolute(path)?;
    let url = format!("file:{}", checked(&full)?);
    let mut options = ff::Dictionary::new();
    options.set("protocol_whitelist", "file");
    options.set("format_whitelist", &DEMUXERS.join(","));
    // A numeric name such as 1.jpg otherwise selects image2, which can read neighbouring
    // files. Choose a single-file demuxer by the bytes, keeping image2 out of the whitelist.
    let mut head = Vec::with_capacity(12);
    std::fs::File::open(path)?.take(12).read_to_end(&mut head)?;
    let format = match crate::photo::Format::of_head(&head) {
        Some(crate::photo::Format::Jpeg) => Some(c"jpeg_pipe"),
        Some(crate::photo::Format::Png) => Some(c"png_pipe"),
        Some(crate::photo::Format::Tiff) => Some(c"tiff_pipe"),
        Some(crate::photo::Format::Webp) => Some(c"webp_pipe"),
        _ if head.starts_with(&[0x76, 0x2f, 0x31, 0x01]) => Some(c"exr_pipe"),
        _ => None,
    };
    let input = match format {
        Some(format) => ffi::input_with_format(&url, format, options),
        None => ff::format::input_with_dictionary(&url, options).map_err(|error| error.to_string()),
    }
    .map_err(MediaError::Open)?;
    refuse_unread_prores_raw(&input, path)?;
    Ok(input)
}

/// Refuse a file whose picture is `ProRes` RAW where its source cannot be used (switched off, or
/// a libav before FFmpeg 9), as a file whose plugin cannot be used is: nothing of it is read
/// through libav then, its picture or its sound, as nothing of a file of a plugin that is not
/// installed is. Any other file is let through, whatever its streams are.
fn refuse_unread_prores_raw(input: &Input, path: &Path) -> Result<(), MediaError> {
    let prores_raw = input.streams().any(|stream| {
        let parameters = stream.parameters();
        parameters.medium() == Type::Video && parameters.id() == ff::codec::Id::PRORES_RAW
    });
    if !prores_raw {
        return Ok(());
    }
    match raw::shared().route_media(path, Some(crate::prores_raw::CODEC)) {
        Route::Needs(known, problem) => Err(raw::needed(known, problem)),
        Route::Raw(_) | Route::Libav => Ok(()),
    }
}

/// The index of the picture of a file, if it has one: the best stream of pictures that is not
/// the cover of an album.
///
/// # Errors
/// This build of libav cannot decode it: then the file cannot be used, rather than be taken
/// for sound alone.
pub(crate) fn video_stream(input: &Input) -> Result<Option<usize>, MediaError> {
    let picture = |stream: &Stream| {
        stream.parameters().medium() == Type::Video
            && !stream.disposition().contains(Disposition::ATTACHED_PIC)
    };
    let Some(stream) = input
        .streams()
        .best(Type::Video)
        .filter(picture)
        .or_else(|| input.streams().find(picture))
    else {
        return Ok(None);
    };
    let codec = stream.parameters().id();
    if ff::decoder::find(codec).is_none() {
        return Err(MediaError::Unsupported(format!(
            "this build of libav cannot decode its picture, of {}",
            codec.name()
        )));
    }
    Ok(Some(stream.index()))
}

/// The rate of the frames of a picture (see the crate's doc).
pub(crate) fn rate(stream: &Stream, path: &Path) -> Option<Rate> {
    let pair = |rational: ff::Rational| (rational.numerator(), rational.denominator());
    let declared = timing::rate_of(pair(stream.rate()), pair(stream.avg_frame_rate()));
    let rate = declared?;
    if u64::from(rate.num) <= 240 * u64::from(rate.den) {
        return Some(rate);
    }
    // Some WebM files give the timestamp clock as r_frame_rate. Measure the
    // presentation cadence on a separate input to leave the decoder at the start.
    let mut input = open(path).ok()?;
    let (num, den) = base(stream).ok()?;
    let mut times = Vec::new();
    for _ in 0..512 {
        let mut packet = ff::Packet::empty();
        if packet.read(&mut input).is_err() {
            break;
        }
        if packet.stream() == stream.index() {
            if let Some(pts) = packet.pts() {
                times.push(pts);
            }
            if times.len() == 48 {
                break;
            }
        }
    }
    times.sort_unstable();
    times.dedup();
    let span = times.last()?.checked_sub(*times.first()?)?;
    let count = i64::try_from(times.len()).ok()? - 1;
    let measured = (
        i32::try_from(count.checked_mul(den)?).ok()?,
        i32::try_from(span.checked_mul(num)?).ok()?,
    );
    timing::rate_of((0, 1), measured)
}

/// The time base of a stream as `(num, den)`, both above 0.
pub(crate) fn base(stream: &Stream) -> Result<(i64, i64), MediaError> {
    let base = stream.time_base();
    let (num, den) = (base.numerator(), base.denominator());
    if num <= 0 || den <= 0 {
        return Err(MediaError::Unsupported(format!(
            "its stream has a time base of {num}/{den}"
        )));
    }
    Ok((num.into(), den.into()))
}

/// How long a stream lasts, in its time base written as the scale `den` (see the crate's doc).
/// `rate` is the rate of its frames, if it is a picture.
fn duration(input: &mut Input, index: usize, rate: Option<Rate>) -> Result<Time, MediaError> {
    let stream = input.stream(index).ok_or(MediaError::NoStreams)?;
    let (num, den) = base(&stream)?;
    let scale =
        u32::try_from(den).map_err(|_| MediaError::Unsupported("a time base too fine".into()))?;
    let said = stream.duration();
    let ticks = if said > 0 {
        said
    } else {
        end_of(input, index, rate)?
    };
    let ticks = i64::try_from(i128::from(ticks) * i128::from(num))
        .map_err(|_| MediaError::Unsupported("it lasts too long".into()))?;
    // The last packet's timestamp and duration are separately rounded to stream ticks.
    // Restore one missing tick at a frame boundary without rounding a partial frame up.
    let ticks = rate.map_or(ticks, |fps| {
        let frame_units = i128::from(scale) * i128::from(fps.den);
        let places = i128::from(ticks) * i128::from(fps.num);
        let frames = (places + frame_units / 2) / frame_units;
        let end = fps.ticks_of(i64::try_from(frames).unwrap_or(i64::MAX), scale);
        if end > ticks && end - ticks <= num {
            end
        } else {
            ticks
        }
    });
    Ok(Time { ticks, scale })
}

/// How far before the end of a file its last packets are read for, in microseconds.
const END_READ: i64 = 10_000_000;

/// Where a stream ends, from its start, in its time base: the end of its last packet, read
/// from the packets of the last [`END_READ`] of the file (and its key frame before that). The
/// end of a packet is its timestamp and its duration, or a frame of `rate` where it has none.
fn end_of(input: &mut Input, index: usize, rate: Option<Rate>) -> Result<i64, MediaError> {
    let unknown = || MediaError::Unsupported("it does not say how long it lasts".into());
    let (start, (num, den)) = {
        let stream = input.stream(index).ok_or(MediaError::NoStreams)?;
        (
            Some(stream.start_time()).filter(|&start| start != ff::ffi::AV_NOPTS_VALUE),
            base(&stream)?,
        )
    };
    let frame = rate.map_or(0, |rate| {
        // The ticks of a frame, rounded down: `den * rate.den / (num * rate.num)`.
        let ticks =
            i128::from(den) * i128::from(rate.den) / (i128::from(num) * i128::from(rate.num));
        i64::try_from(ticks).unwrap_or(0)
    });
    let total = input.duration();
    if total > 0 {
        // From the start of the file, which the stream's start is near, in the time base.
        let near_end = i128::from(total - END_READ).max(0) * i128::from(den)
            / (i128::from(num) * i128::from(ff::ffi::AV_TIME_BASE));
        let near_end = start
            .unwrap_or(0)
            .saturating_add(i64::try_from(near_end).unwrap_or(0));
        // Where it cannot seek, it reads from where it is: the start.
        let _ = ffi::seek(input, index, near_end, true);
    }
    ffi::discard_others(input, index);
    let mut first = None;
    let mut end: Option<i64> = None;
    loop {
        let mut packet = ff::Packet::empty();
        match packet.read(input) {
            Ok(()) if packet.stream() == index => {
                if let Some(pts) = packet.pts().or(packet.dts()) {
                    let lasts = if packet.duration() > 0 {
                        packet.duration()
                    } else {
                        frame
                    };
                    let ends = pts.saturating_add(lasts);
                    end = Some(end.map_or(ends, |end| end.max(ends)));
                    first = Some(first.map_or(pts, |first: i64| first.min(pts)));
                }
            }
            Ok(()) => {}
            Err(_) => break,
        }
    }
    let end = end.ok_or_else(unknown)?;
    let start = start.or(first).ok_or_else(unknown)?;
    Ok(end.saturating_sub(start).max(0))
}

/// The picture of a file.
fn picture(stream: &Stream, path: &Path) -> Result<VideoFacts, MediaError> {
    let parameters = ffi::parameters(stream);
    let (Ok(width), Ok(height)) = (
        u32::try_from(parameters.width),
        u32::try_from(parameters.height),
    ) else {
        return Err(MediaError::Unsupported("its picture has no size".into()));
    };
    if width == 0 || height == 0 {
        return Err(MediaError::Unsupported("its picture has no size".into()));
    }
    let rate = rate(stream, path)
        .ok_or_else(|| MediaError::Unsupported("its picture has no rate of frames".into()))?;
    let bits = ffi::depth_of_number(parameters.format)
        .or_else(|| {
            u8::try_from(parameters.bits_per_raw_sample)
                .ok()
                .filter(|&bits| bits > 0)
        })
        .unwrap_or(8);
    Ok(VideoFacts {
        still: false,
        width,
        height,
        rate,
        codec: stream.parameters().id().name().to_owned(),
        bits,
        rotation: rotation(stream),
        mirror: false,
        color: Some(color::of_stream(
            stream,
            ffi::pixel_of_number(parameters.format),
        )),
    })
}

/// The colours of the picture of a file, with what its first frame says where the stream may
/// lack it: the side data of HDR, which an encoder may write in the frames only (as x265 writes
/// it, in SEI). The first frame is decoded on the processor for that, and only for a picture of
/// PQ or HLG that lacks it; a frame that cannot be decoded leaves the colours of the stream.
fn from_first_frame(path: &Path, stream: ColorFacts) -> ColorFacts {
    if !color::wants_frame(&stream) {
        return stream;
    }
    let first = VideoDecoder::open(path, Hardware::Off)
        .and_then(|mut decoder| decoder.next_decoded())
        .ok()
        .flatten();
    match first {
        Some(first) => color::merged(&stream, &first.color()),
        None => stream,
    }
}

/// Whether an open file is a still: a picture of one of the demuxers of stills of libav.
pub(crate) fn is_still(input: &Input) -> bool {
    matches!(
        input.format().name(),
        "png_pipe" | "jpeg_pipe" | "webp_pipe" | "tiff_pipe" | "exr_pipe"
    )
}

/// How a still is shown upright, where its EXIF says: the orientation of the EXIF of a JPEG, a
/// PNG or a WebP, the tag of a TIFF. None for a file that is not one of these stills, and for a
/// still whose EXIF says nothing of it or cannot be read. Only the head of the file is read
/// (of a PNG, its chunks up to the one of EXIF).
pub(crate) fn still_orientation(input: &Input, path: &Path) -> Option<crate::photo::Orientation> {
    if !is_still(input) || input.format().name() == "exr_pipe" {
        return None;
    }
    crate::photo::orientation_of_file(path)
}

/// The sound of a file.
fn sound(stream: &Stream) -> Result<AudioFacts, MediaError> {
    let parameters = ffi::parameters(stream);
    let rate = u32::try_from(parameters.sample_rate)
        .ok()
        .filter(|&rate| rate > 0)
        .ok_or_else(|| MediaError::Unsupported("its sound has no rate of samples".into()))?;
    let channels = u16::try_from(parameters.channels)
        .ok()
        .filter(|&channels| channels > 0)
        .ok_or_else(|| MediaError::Unsupported("its sound has no channels".into()))?;
    Ok(AudioFacts {
        rate,
        channels,
        codec: stream.parameters().id().name().to_owned(),
        // Filled in by `sound_facts` for the sound of a file.
        layout: None,
        streams: None,
    })
}

/// How far the picture of a stream is turned clockwise to be shown upright, by its display
/// matrix: 0, 90, 180 or 270.
fn rotation(stream: &Stream) -> i16 {
    stream
        .side_data()
        .find(|data| data.kind() == ff::codec::packet::side_data::Type::DisplayMatrix)
        .and_then(|data| {
            let words: Vec<i32> = data
                .data()
                .as_chunks::<4>()
                .0
                .iter()
                .map(|word| i32::from_ne_bytes(*word))
                .collect();
            clockwise(words.get(..9)?)
        })
        .unwrap_or(0)
}

/// How far a display matrix turns a picture clockwise, to the nearest quarter turn.
///
/// The matrix turns it counterclockwise by `av_display_rotation_get`, whose reckoning this is:
/// `atan2(b / |(b, e)|, a / |(a, d)|)` of the matrix `[a b u; d e v; x y w]` is how far it turns
/// it clockwise. A matrix that mirrors the picture (whose determinant is below 0) is read as a
/// mirror left to right, as `av_display_matrix_flip` makes it by turning the signs of `a` and
/// `d`, and a turn: those signs are turned back, and the turn is given. None for a matrix that
/// does not turn a picture.
pub(crate) fn clockwise(matrix: &[i32]) -> Option<i16> {
    let (mut a, b, mut d, e) = (
        f64::from(matrix[0]),
        f64::from(matrix[1]),
        f64::from(matrix[3]),
        f64::from(matrix[4]),
    );
    if a * e - b * d < 0.0 {
        (a, d) = (-a, -d);
    }
    let (across, down) = (a.hypot(d), b.hypot(e));
    if across == 0.0 || down == 0.0 {
        return None;
    }
    let degrees = (b / down).atan2(a / across).to_degrees();
    // Within ±180 degrees, so a whole number of quarter turns between -2 and 2.
    #[allow(clippy::cast_possible_truncation)]
    let quarters = (degrees / 90.0).round() as i16;
    Some(quarters.rem_euclid(4) * 90)
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: i32 = 1 << 16;

    #[test]
    fn the_name_of_a_reel_is_trimmed_and_cut_to_what_the_model_keeps() {
        assert_eq!(reel_of("A001").as_deref(), Some("A001"));
        assert_eq!(reel_of("  A001_C003\t\n").as_deref(), Some("A001_C003"));
        assert_eq!(reel_of("卷 一\u{0}").as_deref(), Some("卷 一"));
        assert_eq!(reel_of(""), None);
        assert_eq!(reel_of(" \u{7} "), None);
        let long = "r".repeat(LONGEST_REEL + 40);
        assert_eq!(reel_of(&long).as_deref().map(str::len), Some(LONGEST_REEL));
    }

    /// The facts of ten seconds of sound alone at 48000 samples a second, or of a picture
    /// with that sound.
    fn facts(picture: bool) -> Facts {
        Facts {
            duration: Time {
                ticks: 480_000,
                scale: 48000,
            },
            video: picture.then(|| VideoFacts {
                still: false,
                width: 1920,
                height: 1080,
                rate: Rate { num: 25, den: 1 },
                codec: "h264".into(),
                bits: 8,
                rotation: 0,
                mirror: false,
                color: None,
            }),
            audio: Some(AudioFacts {
                rate: 48000,
                channels: 2,
                codec: "pcm_s16le".into(),
                layout: None,
                streams: None,
            }),
            timecode: None,
            reel: None,
            time_reference: None,
        }
    }

    #[test]
    fn the_time_reference_of_sound_alone_counts_samples_of_the_day_at_its_rate() {
        let sound = facts(false);
        let at = |ticks: i64| Time {
            ticks,
            scale: 48000,
        };
        assert_eq!(
            time_reference_of("172800000", &sound),
            Some(at(172_800_000))
        );
        assert_eq!(time_reference_of(" 0 ", &sound), Some(at(0)));
        assert_eq!(
            time_reference_of("4147199999", &sound),
            Some(at(4_147_199_999))
        );
        // A day of samples or more, what no count is, and what is no number at all.
        for wrong in [
            "4147200000",
            "18446744073709551615",
            "-1",
            "",
            "12:00:00",
            "1.5",
        ] {
            assert_eq!(time_reference_of(wrong, &sound), None, "{wrong:?}");
        }
        // A picture has a timecode, and no time reference.
        assert_eq!(time_reference_of("172800000", &facts(true)), None);
    }

    #[test]
    fn a_matrix_that_ffmpeg_writes_for_a_display_rotation_of_90_turns_clockwise_by_270() {
        // `-display_rotation 90`, a quarter turn counterclockwise, as ffprobe shows it.
        let matrix = [0, -ONE, 0, ONE, 0, 0, 0, 0, 1 << 30];
        assert_eq!(clockwise(&matrix), Some(270));
    }

    #[test]
    fn the_other_matrices_turn_as_they_say() {
        assert_eq!(clockwise(&[ONE, 0, 0, 0, ONE, 0, 0, 0, 1 << 30]), Some(0));
        assert_eq!(clockwise(&[0, ONE, 0, -ONE, 0, 0, 0, 0, 1 << 30]), Some(90));
        assert_eq!(
            clockwise(&[-ONE, 0, 0, 0, -ONE, 0, 0, 0, 1 << 30]),
            Some(180)
        );
        // Mirrored left to right, and not turned: no turn, not a half turn.
        assert_eq!(clockwise(&[-ONE, 0, 0, 0, ONE, 0, 0, 0, 1 << 30]), Some(0));
        // Mirrored upside down: a mirror left to right and a half turn.
        assert_eq!(
            clockwise(&[ONE, 0, 0, 0, -ONE, 0, 0, 0, 1 << 30]),
            Some(180)
        );
        // Turned a quarter clockwise, then mirrored left to right.
        assert_eq!(clockwise(&[0, ONE, 0, ONE, 0, 0, 0, 0, 1 << 30]), Some(90));
        assert_eq!(clockwise(&[0; 9]), None);
    }
}

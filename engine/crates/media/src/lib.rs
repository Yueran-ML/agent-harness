//! Sources: what a file is and what it holds, and the pictures in it, read with libav
//! (FFmpeg's libraries), on the graphics card where it can; and files written, their pictures
//! encoded on the graphics card where it has an encoder.
//!
//! - [`identity`] tells a file from another one at the same path, as the editing of Python
//!   does.
//! - [`probe`] says what a file holds: how long it lasts, its picture and its sound; [`gop`]
//!   how the frames of its picture are coded (key frames, B-frames).
//! - [`VideoDecoder`] gives any frame of its picture, and the frames after it one at a time,
//!   and the key frame at or before a frame, to be shown first while a frame is sought.
//! - [`AudioDecoder`] gives the samples of its sound from any place, converted to the rate and
//!   the channels that they are played with.
//! - [`Writer`] writes a picture and its sound into a file of MP4 or `QuickTime`: the picture in
//!   H.264 or HEVC by an encoder of the graphics card ([`encoders_for`]), or in `ProRes`, the
//!   sound in AAC.
//! - [`light`] measures the light of the frames of a picture of PQ as they are given to their
//!   encoder (`MaxCLL` and `MaxFALL` of CTA-861.3), and [`vivid`], [`hevc_sei`], [`cuvv`] and
//!   [`vivid_check`] make, write and read back the dynamic metadata of HDR Vivid: an SEI of
//!   each frame of HEVC, and a box of the file.
//! - [`photo`] reads a photograph whole, at the depth of its file, with its orientation, its
//!   colours and its EXIF: JPEG, PNG, TIFF and WebP with the crate `image`, HEIF and AVIF with
//!   libav.
//! - [`raw`] is camera raw: what reads the files of a format of it (a [`raw::RawSource`]), and
//!   which source reads a file, asked before libav is given any; [`plugin`] is the first kind
//!   of source, a program apart from the engine that holds the library of the maker of a
//!   camera, spoken with over its pipes.
//!
//! # Times
//!
//! The duration of a file is counted in the time base of the stream that it is cut by: its
//! picture if it has one, else its sound. A time base of `num/den` seconds is written as the
//! scale `den`, and a count of `n` of its ticks as `n * num` ticks of that scale, so that no
//! place in the stream is lost to rounding (a time base is `1/den` in nearly every file, and
//! then a tick is a tick). A time counts from the start of the stream, its first frame, which
//! need not be at 0. So a place in a source that a client gives in the scale of the duration
//! of its media is a place in that stream, as the model requires ([`clavilux_model::Clip`]).
//!
//! # Frames
//!
//! A frame of a picture is numbered by the rate of the picture ([`VideoFacts::rate`]): the
//! frame whose timestamp is `t` is `round((t - start) / ticks_per_frame)`, where `start` is the
//! start of the stream, or the timestamp of its first frame where the file does not say. The
//! rate is the one that the timestamps are laid on (`r_frame_rate`), unless the mean rate of the
//! frames (`avg_frame_rate`) is more than 1% from it: then it is the standard rate nearest to
//! that mean, as the editing of Python takes it (with 100, 119.88, 120 and 240 a second beside
//! its rates). Where frames come at changing times, a number may be had by none of them, and
//! then the frame shown there is the one before; or by two, and then
//! [`VideoDecoder::frame_at`] gives the first and [`VideoDecoder::next`] the second.
//!
//! # Colours
//!
//! [`VideoFacts::color`] is what a file says of the colours of its picture: the primaries, the
//! transfer and the matrix as H.273 numbers them (the NCLC of `QuickTime`, the VUI of H.264 and
//! HEVC), its range, the siting of its chroma, and the side data of HDR (the mastering display
//! of SMPTE ST 2086 and the light levels of CTA-861.3), from the parameters of its stream and,
//! for PQ and HLG, from its first frame where the stream lacks them. [`input_space`] decides
//! from them the colour space that the picture is in, as `DaVinci Resolve` does; [`YuvMatrix`]
//! and [`levels`] how its Y'CbCr is made R'G'B'.
//!
//! A [`Picture`] is always 4:2:0. A [`NativePicture`] ([`Converter::native`]) keeps the chroma
//! of 4:2:2 and 4:4:4 in 16 bits (P216 and P416), and says the matrix and range of its codes.
//!
//! # Rotation
//!
//! [`VideoFacts::rotation`] is how far a picture is turned **clockwise** to be shown upright,
//! as the model has it. ffprobe, and so the editing of Python, give the turn counterclockwise:
//! their 90 is 270 here, and a project of the editing of Python is moved over with
//! `(360 - r) % 360`. A still is turned as its EXIF says, and mirrored left to right before it
//! is turned where its EXIF says so too ([`VideoFacts::mirror`]); a decoder told so by those
//! facts ([`VideoDecoder::set_mirrored`]) marks each picture that it gives of it
//! ([`NativePicture::mirrored`]).
//!
//! # Linking
//!
//! libav is linked dynamically: an LGPL shared build of FFmpeg 9.0 (avformat, avcodec, avutil,
//! swscale and swresample). To build, `FFMPEG_DIR` names the build on Windows (its `include`
//! and `lib`), and pkg-config finds it elsewhere; `LIBCLANG_PATH` names libclang for the
//! bindings. To run,
//! the libraries must be found by the system: on Windows the DLLs of `<FFMPEG_DIR>\bin` lie
//! beside the program, as they will once it is packaged, or that directory is on `PATH`. A test
//! of this workspace that cannot find them ends at once with `STATUS_DLL_NOT_FOUND`
//! (`0xc0000135`), before any test runs. Put the directory at the end of `PATH`, so that a
//! full `ffmpeg` found earlier on it still makes the media of the tests (see
//! `tests/support`):
//!
//! ```text
//! $env:PATH = "$env:PATH;$env:FFMPEG_DIR\bin"     # PowerShell
//! export PATH="$PATH:$FFMPEG_DIR/bin"              # Git Bash
//! ```
//!
//! libav writes nothing: its log is turned off before it is first used, since the engine's
//! stderr carries lines of JSON only.

mod audio;
pub mod cinema_dng;
mod color;
pub mod cuvv;
mod decode;
mod encode;
mod error;
#[allow(unsafe_code)]
mod ffi;
pub mod hevc_sei;
mod identity;
pub mod lens;
pub mod light;
mod native;
pub mod photo;
pub mod plugin;
mod probe;
pub mod prores_raw;
pub mod raw;
mod raw_audio;
pub mod raw_still;
mod subtitle;
mod timing;
pub mod vivid;
pub mod vivid_check;

pub use audio::{sound_start, AudioDecoder, AudioFormat, AudioStreams, Samples};
/// Camera raw read with `LibRaw`, in the engine (`cinema_dng`, `raw_still`), and the small DNGs
/// that tests write (`clavilux_libraw::synthetic`).
pub use clavilux_libraw;
pub use clavilux_model::{
    input_space, AudioFacts, Basis, ColorFacts, ColorRange, Facts, Gamma, Gamut, Identity,
    InputSpace, Rate, Time, VideoFacts,
};
/// The developing of camera raw that the engine does itself, whose mosaics, sensors and
/// developers a [`PictureFormat::Mosaic`] picture carries and is developed by.
pub use clavilux_raw;
pub use color::{levels, YuvMatrix};
pub use decode::{
    video_start, Converter, Decoded, Hardware, HardwarePath, Picture, Rgba, VideoDecoder,
};
pub use encode::{
    encoders_for, encoders_for_picture, lacks_b_frames, mxf_takes, opens, AudioCodec,
    AudioSettings, BitRate, Codec, ColorTags, ContentLight, DnxProfile, EncoderPath, Mastering,
    ProResProfile, Profile, Quality, SoundTrack, SoundWriter, Timecode, Tracks, VideoOptions,
    VideoSettings, Writer, AUDIO_BIT_RATE, DNXHR_LEAST,
};
pub use error::MediaError;
pub use ffi::virtual_machine;
pub use identity::identity;
pub use native::{Alpha, NativePicture, PictureFormat, RawMosaic};
pub use probe::{
    frame_count, frame_numbers, gop, origination, probe, probe_in, probe_reporting, sounds, Gop,
    Origination, SoundStream, Sounds, DEMUXERS,
};
pub use raw_audio::{unheard, Unheard};
pub use subtitle::{language_code, TextCue, TextTrack};

/// Whether a name is that of an `AppleDouble` file: `._` and the name of another file, with its
/// extension, which macOS writes beside that file to keep its extended attributes on a volume
/// that keeps none (exFAT, FAT32 and some network shares). Such a file is never what its
/// extension says, so a folder that is looked in for files by their extensions (the frames of
/// `CinemaDNG` and their WAV, LUTs, presets) passes it over, on every system, since a volume that
/// a Mac wrote to may be read on any.
#[must_use]
pub fn is_apple_double(name: &str) -> bool {
    name.starts_with("._")
}

/// Make libav ready to be used, once: its log is turned off.
fn init() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // SVT-AV1 writes lines of its own, not through libav's log, unless it is told what it
        // may say by this variable of the environment: only what is fatal.
        ffi::set_environment_default(c"SVT_LOG", c"0");
        ffmpeg_next::util::log::set_level(ffmpeg_next::util::log::Level::Quiet);
    });
}

//! Pictures and sound written into a file by each encoder that opens on this machine, and read
//! back: every frame, with the number that it carries, and the sound at its pitch.
//!
//! An encoder of the graphics card that this machine lacks is skipped, unless
//! `CLAVILUX_REQUIRE_GPU` is `1`: then NVENC must open, for H.264 and for HEVC (VideoToolbox on
//! macOS).

mod support;

use std::path::Path;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::Instant;

use clavilux_media::{
    encoders_for, gop, probe, Alpha, AudioCodec, AudioDecoder, AudioSettings, BitRate, Codec,
    ColorTags, Converter, DnxProfile, EncoderPath, Hardware, NativePicture, Picture, PictureFormat,
    ProResProfile, Profile, Quality, Rate, Samples, TextCue, TextTrack, Timecode, Tracks,
    VideoDecoder, VideoOptions, VideoSettings, Writer,
};
use support::number_in;

fn gpu_required() -> bool {
    std::env::var("CLAVILUX_REQUIRE_GPU").as_deref() == Ok("1")
}

/// The encoder of the graphics that must open for H.264 and HEVC where the graphics card is
/// required: VideoToolbox on macOS, NVENC elsewhere.
const REQUIRED: EncoderPath = if cfg!(target_os = "macos") {
    EncoderPath::VideoToolbox
} else {
    EncoderPath::Nvenc
};

/// Cb and Cr of the pictures written, in 8 bits: far from grey, and from each other, so that
/// they cannot be read back swapped.
const CB: u16 = 60;
const CR: u16 = 200;

/// A picture of `width` × `height` in 8 or 10 bits, of luma 128 and of Cb [`CB`] and Cr [`CR`],
/// its rows a little longer than they need be, to be numbered by [`stamp`].
fn coloured(width: u32, height: u32, bits: u8) -> Picture {
    let bytes = if bits > 8 { 2 } else { 1 };
    let (width_px, height_px) = (width as usize, height as usize);
    let stride = width_px.div_ceil(2) * 2 * bytes + 96;
    let mut picture = Picture {
        frame: 0,
        width,
        height,
        bits,
        luma: vec![0; stride * height_px],
        chroma: vec![0; stride * height_px.div_ceil(2)],
        luma_stride: stride,
        chroma_stride: stride,
    };
    for y in 0..height_px {
        for x in 0..width_px {
            put(&mut picture.luma, y * stride, x, bits, 128);
        }
    }
    for y in 0..height_px.div_ceil(2) {
        for x in 0..width_px.div_ceil(2) * 2 {
            let value = if x % 2 == 0 { CB } else { CR };
            put(&mut picture.chroma, y * stride, x, bits, value);
        }
    }
    picture
}

/// Write a sample of 8 bits, made 10 where the plane is P010, at `x` of the row from `row`.
fn put(plane: &mut [u8], row: usize, x: usize, bits: u8, value: u16) {
    if bits > 8 {
        let bytes = ((value * 4) << 6).to_le_bytes();
        plane[row + 2 * x..row + 2 * x + 2].copy_from_slice(&bytes);
    } else {
        plane[row + x] = u8::try_from(value).unwrap();
    }
}

/// Number a picture as the media of the tests are: three blocks of 64×64 in its top left
/// corner, each a hexadecimal digit `d`, the least significant leftmost, of luma `16 + 14·d`
/// (`64 + 56·d` in 10 bits).
fn stamp(picture: &mut Picture, frame: i64) {
    picture.frame = frame;
    for y in 0..64 {
        for x in 0..192 {
            let digit = u16::try_from((frame >> (4 * (x / 64))) & 15).unwrap();
            let row = y * picture.luma_stride;
            if picture.bits > 8 {
                let bytes = ((64 + 56 * digit) << 6).to_le_bytes();
                picture.luma[row + 2 * x..row + 2 * x + 2].copy_from_slice(&bytes);
            } else {
                picture.luma[row + x] = u8::try_from(16 + 14 * digit).unwrap();
            }
        }
    }
}

/// One test at a time that encodes on the graphics: Quick Sync of Intel, given a few files to
/// encode at once, may stall for a hundred seconds and then fail, and an export runs alone.
fn one_at_a_time() -> MutexGuard<'static, ()> {
    static ONE: Mutex<()> = Mutex::new(());
    ONE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The encoders of `codec` to be tried here; NVENC (VideoToolbox on macOS) must be among them
/// where the graphics card is required.
fn encoders(codec: Codec) -> Vec<EncoderPath> {
    let mut found = encoders_for(codec);
    // Media Foundation, and VideoToolbox allowed the processor, which write where no card does,
    // have tests of their own.
    found.retain(|encoder| !encoder.is_fallback());
    eprintln!("{codec:?} opens with {found:?}");
    if gpu_required() && codec != Codec::ProRes {
        assert!(
            found.contains(&REQUIRED),
            "CLAVILUX_REQUIRE_GPU is 1, and {REQUIRED} does not open for {codec:?}"
        );
    }
    found
}

/// Write 60 numbered frames of 1080p with `encoder`, and read them back: how many there are,
/// the number that each carries, and the size, rate, codec and bits that the file says.
fn written_and_read(
    file: &Path,
    encoder: EncoderPath,
    codec: Codec,
    bits_in: u8,
    bits_out: u8,
    rate: Rate,
) {
    let settings = VideoSettings {
        codec,
        width: 1920,
        height: 1080,
        rate,
        bits: bits_out,
        quality: Quality::High,
    };
    let mut writer = Writer::create_on(file, encoder, settings, None).unwrap();
    assert_eq!(writer.encoder(), encoder);
    let mut picture = coloured(1920, 1080, bits_in);
    let started = Instant::now();
    for frame in 0..60 {
        stamp(&mut picture, frame);
        writer.video(&picture).unwrap();
    }
    writer.finish().unwrap();
    eprintln!(
        "{}: 60 frames with {encoder:?} in {:?}",
        file.display(),
        started.elapsed()
    );

    let facts = probe(file).unwrap();
    let video = facts.video.unwrap();
    assert_eq!((video.width, video.height), (1920, 1080));
    assert_eq!(video.rate, rate);
    assert_eq!(video.codec, codec.name());
    assert_eq!(
        video.bits,
        if codec == Codec::ProRes { 10 } else { bits_out }
    );
    assert!(facts.audio.is_none());

    // As long as its 60 frames, within a frame.
    #[allow(clippy::cast_precision_loss)]
    let seconds = facts.duration.ticks as f64 / f64::from(facts.duration.scale);
    let frame = f64::from(rate.den) / f64::from(rate.num);
    assert!(
        (seconds - 60.0 * frame).abs() <= frame,
        "{}: {seconds} s",
        file.display()
    );

    let mut decoder = VideoDecoder::open(file, Hardware::Off).unwrap();
    let mut count = 0;
    while let Some(picture) = decoder.next().unwrap() {
        assert_eq!(picture.frame, count);
        assert_eq!(
            number_in(&picture.luma, picture.luma_stride, picture.bits),
            Some(count),
            "frame {count} of {}",
            file.display()
        );
        // Cb and Cr where they were, away from the numbers, in 8 bits.
        let at = 300 * picture.chroma_stride + 1000 * if picture.bits > 8 { 2 } else { 1 };
        let sample = |at: usize| {
            if picture.bits > 8 {
                u16::from_le_bytes([picture.chroma[at], picture.chroma[at + 1]]) >> 8
            } else {
                u16::from(picture.chroma[at])
            }
        };
        let step = if picture.bits > 8 { 2 } else { 1 };
        let (cb, cr) = (sample(at), sample(at + step));
        assert!(
            // SVT-AV1 of 10 bits strays by 5 at its medium quality; the others by less.
            cb.abs_diff(CB) <= 6 && cr.abs_diff(CR) <= 6,
            "frame {count} of {}: Cb {cb} and Cr {cr}, not {CB} and {CR}",
            file.display()
        );
        count += 1;
    }
    // The last frame is there, numbered 59.
    assert_eq!(count, 60);

    // The index of the file is before its data, so that it plays as it is downloaded.
    let bytes = std::fs::read(file).unwrap();
    let at = |name: &[u8]| bytes.windows(4).position(|window| window == name).unwrap();
    assert!(at(b"moov") < at(b"mdat"), "{}", file.display());
}

#[test]
fn h264_of_8_bits_is_written_and_read_back_frame_by_frame() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    for encoder in encoders(Codec::H264) {
        let file = directory.path().join(format!("{encoder:?}.mp4"));
        let ntsc = Rate {
            num: 30000,
            den: 1001,
        };
        written_and_read(&file, encoder, Codec::H264, 8, 8, ntsc);
    }
}

#[test]
fn hevc_of_10_bits_is_written_and_read_back_frame_by_frame() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    for encoder in encoders(Codec::Hevc) {
        let file = directory.path().join(format!("{encoder:?}.mp4"));
        let rate = Rate { num: 25, den: 1 };
        written_and_read(&file, encoder, Codec::Hevc, 10, 10, rate);
    }
}

#[test]
fn hevc_of_10_bits_is_written_from_pictures_of_8_bits() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    for encoder in encoders(Codec::Hevc) {
        let file = directory.path().join(format!("{encoder:?}.mov"));
        let rate = Rate { num: 50, den: 1 };
        written_and_read(&file, encoder, Codec::Hevc, 8, 10, rate);
    }
}

#[test]
fn prores_is_written_from_pictures_of_10_and_8_bits_and_read_back_frame_by_frame() {
    let found = encoders(Codec::ProRes);
    assert_eq!(found, [EncoderPath::ProResKs]);
    let directory = tempfile::tempdir().unwrap();
    let rate = Rate { num: 24, den: 1 };
    for bits in [10, 8] {
        let file = directory.path().join(format!("{bits}.mov"));
        written_and_read(&file, EncoderPath::ProResKs, Codec::ProRes, bits, 10, rate);
    }
}

/// A picture of `format` (P216 or P416) in 10 bits, of luma 128 of 8 bits, whose rows of chroma
/// are by turns of Cb [`CB`] and Cr [`CR`] and of the two the other way about: what a picture of
/// 4:2:0, one sample of chroma to two rows, cannot hold.
fn striped(width: u32, height: u32, format: PictureFormat) -> NativePicture {
    let (across, _) = format.chroma_shift();
    let (width_px, height_px) = (width as usize, height as usize);
    let samples = width_px >> across;
    let luma_stride = (2 * width_px).next_multiple_of(64);
    let chroma_stride = (4 * samples).next_multiple_of(64);
    let code = |value: u16| ((value * 4) << 6).to_le_bytes();
    let mut luma = vec![0; luma_stride * height_px];
    let mut chroma = vec![0; chroma_stride * height_px];
    for y in 0..height_px {
        for x in 0..width_px {
            luma[y * luma_stride + 2 * x..][..2].copy_from_slice(&code(128));
        }
        let (cb, cr) = if y % 2 == 0 { (CB, CR) } else { (CR, CB) };
        for x in 0..samples {
            chroma[y * chroma_stride + 4 * x..][..2].copy_from_slice(&code(cb));
            chroma[y * chroma_stride + 4 * x + 2..][..2].copy_from_slice(&code(cr));
        }
    }
    NativePicture {
        width,
        height,
        format,
        bits: 10,
        luma,
        chroma,
        luma_stride,
        chroma_stride,
        chroma_location: 1,
        range: clavilux_media::ColorRange::Limited,
        ..NativePicture::default()
    }
}

#[test]
fn prores_422_keeps_the_chroma_of_each_row_of_a_picture_of_4_2_2() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("rows.mov");
    let settings = VideoSettings {
        codec: Codec::ProRes,
        width: 320,
        height: 180,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::High,
    };
    let mut writer = Writer::create_on(&file, EncoderPath::ProResKs, settings, None).unwrap();
    let picture = striped(320, 180, PictureFormat::P216);
    for _ in 0..3 {
        writer.video_native(&picture).unwrap();
    }
    // What the encoder does not take as it is is refused, and nothing is written of it: 4:4:4,
    // alpha, other bits, another size.
    let mut wrong = vec![striped(320, 180, PictureFormat::P416)];
    wrong.push(NativePicture {
        bits: 12,
        ..picture.clone()
    });
    wrong.push(NativePicture {
        alpha: Alpha::Straight,
        alpha_plane: picture.luma.clone(),
        ..picture.clone()
    });
    wrong.push(striped(318, 180, PictureFormat::P216));
    wrong.push(NativePicture {
        chroma: picture.chroma[..picture.chroma.len() - 64].to_vec(),
        ..picture.clone()
    });
    for wrong in &wrong {
        let error = writer.video_native(wrong).err().unwrap();
        assert_eq!(error.reason(), "encode", "{error}");
    }
    // A picture of 4:2:0 is still taken, its chroma spread over its two rows.
    writer.video(&coloured(320, 180, 10)).unwrap();
    assert_eq!(writer.frames(), 4);
    writer.finish().unwrap();

    let mut decoder = VideoDecoder::open(&file, Hardware::Off).unwrap();
    for frame in 0..3 {
        let raw = decoder.decoded_at(frame).unwrap();
        let read = Converter::new().native(&raw).unwrap();
        assert_eq!((read.format, read.bits), (PictureFormat::P216, 10));
        for y in 0..180 {
            let (cb, cr) = if y % 2 == 0 { (CB, CR) } else { (CR, CB) };
            for x in [2, 100, 317] {
                let codes = read.ycc(x, y);
                assert!(
                    codes[0].abs_diff(512) <= 8
                        && codes[1].abs_diff(cb * 4) <= 40
                        && codes[2].abs_diff(cr * 4) <= 40,
                    "frame {frame} at ({x}, {y}): {codes:?}"
                );
            }
        }
    }
    // The frame given as 4:2:0 has the one chroma on both rows.
    let raw = decoder.decoded_at(3).unwrap();
    let read = Converter::new().native(&raw).unwrap();
    for y in [40, 41] {
        let [_, cb, cr] = read.ycc(100, y);
        assert!(
            cb.abs_diff(CB * 4) <= 40 && cr.abs_diff(CR * 4) <= 40,
            "{cb}, {cr}"
        );
    }
}

/// A picture of `ProRes` of `prores`, with alpha or without, and nothing else asked of it.
fn of_prores(prores: Option<ProResProfile>, alpha: bool) -> VideoOptions {
    VideoOptions {
        prores,
        alpha,
        ..VideoOptions::default()
    }
}

/// Whether a file names the profile of `ProRes` `profile` as the format of its picture.
fn names_profile(file: &Path, profile: ProResProfile) -> bool {
    let bytes = std::fs::read(file).unwrap();
    let tag = profile.tag();
    bytes.windows(4).any(|window| window == tag)
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each profile in turn, then the qualities and the refusals"
)]
fn prores_is_written_in_each_of_its_six_profiles_and_4444_with_alpha() {
    let directory = tempfile::tempdir().unwrap();
    let (width, height) = (320, 180);
    let settings = |quality| VideoSettings {
        codec: Codec::ProRes,
        width,
        height,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality,
    };
    let tags = ColorTags::default();
    // An alpha that goes from nothing at the left to opaque at the right, the same on every row.
    let ramp = |x: u32| u16::try_from(u64::from(x) * 65535 / u64::from(width - 1)).unwrap();
    for profile in ProResProfile::ALL {
        for alpha in [false, true] {
            if alpha && !profile.is_4444() {
                continue;
            }
            let file = directory.path().join(format!("{profile:?}-{alpha}.mov"));
            let options = of_prores(Some(profile), alpha);
            // Whatever the quality: the profile asked for is the one written.
            let mut writer = Writer::create_on_with(
                &file,
                EncoderPath::ProResKs,
                settings(Quality::Small),
                None,
                &tags,
                &options,
            )
            .unwrap();
            let format = if profile.is_4444() {
                PictureFormat::P416
            } else {
                PictureFormat::P216
            };
            let mut picture = striped(width, height, format);
            if alpha {
                picture.alpha = Alpha::Straight;
                picture.alpha_plane = vec![0; picture.luma.len()];
                for y in 0..height as usize {
                    for x in 0..width {
                        let at = y * picture.luma_stride + 2 * x as usize;
                        picture.alpha_plane[at..at + 2].copy_from_slice(&ramp(x).to_le_bytes());
                    }
                }
            }
            for _ in 0..3 {
                writer.video_native(&picture).unwrap();
            }
            // A picture of the other sampling, or one whose alpha the file does not take or
            // lacks, is not what this encoder takes.
            let other = if profile.is_4444() {
                striped(width, height, PictureFormat::P216)
            } else {
                striped(width, height, PictureFormat::P416)
            };
            assert_eq!(writer.video_native(&other).unwrap_err().reason(), "encode");
            if profile.is_4444() {
                let mut wrong = striped(width, height, PictureFormat::P416);
                if !alpha {
                    wrong.alpha = Alpha::Straight;
                    wrong.alpha_plane = vec![255; wrong.luma.len()];
                }
                assert_eq!(writer.video_native(&wrong).unwrap_err().reason(), "encode");
            }
            // A picture of 4:2:0 is taken by every profile, and is opaque.
            writer.video(&coloured(width, height, 10)).unwrap();
            writer.finish().unwrap();

            assert!(names_profile(&file, profile), "{profile:?}");
            for other in ProResProfile::ALL {
                assert!(
                    other == profile || !names_profile(&file, other),
                    "{other:?}"
                );
            }
            let facts = probe(&file).unwrap();
            assert_eq!(facts.video.as_ref().unwrap().codec, "prores");
            let mut decoder = VideoDecoder::open(&file, Hardware::Off).unwrap();
            for frame in 0..3 {
                let raw = decoder.decoded_at(frame).unwrap();
                let read = Converter::new().native(&raw).unwrap();
                assert_eq!(read.format, format, "{profile:?}");
                // The decoder gives 4444 in 12 bits; its codes are held to those of 10 given.
                let shift = u32::from(read.bits) - 10;
                assert_eq!(
                    read.alpha,
                    if alpha {
                        Alpha::Straight
                    } else {
                        Alpha::Opaque
                    },
                    "{profile:?}"
                );
                // Each row keeps its own chroma, in every profile.
                let most = if profile == ProResProfile::Proxy {
                    80
                } else {
                    40
                };
                for y in [0, 1, 88, 89, 178, 179] {
                    let (cb, cr) = if y % 2 == 0 { (CB, CR) } else { (CR, CB) };
                    for x in [2, 100, 317] {
                        let codes = read.ycc(x, y).map(|code| code >> shift);
                        assert!(
                            codes[0].abs_diff(512) <= 16
                                && codes[1].abs_diff(cb * 4) <= most
                                && codes[2].abs_diff(cr * 4) <= most,
                            "{profile:?}, frame {frame} at ({x}, {y}): {codes:?}"
                        );
                    }
                }
                if alpha {
                    // Alpha is kept without loss: what was given, to a step of 10 bits.
                    for x in [0, 1, 50, 160, 318, 319] {
                        let got = read.alpha_at(x, 90) * 65535.0;
                        assert!(
                            (got - f64::from(ramp(x))).abs() <= 80.0,
                            "{profile:?} at {x}: {got}, not {}",
                            ramp(x)
                        );
                    }
                    assert!(read.alpha_at(0, 0) < 1e-9 && read.alpha_at(319, 179) > 1.0 - 1e-9);
                }
            }
            // The frame given as 4:2:0 is opaque in a file with alpha.
            if alpha {
                let raw = decoder.decoded_at(3).unwrap();
                let read = Converter::new().native(&raw).unwrap();
                assert!(read.alpha_at(0, 0) > 1.0 - 1e-9 && read.alpha_at(200, 100) > 1.0 - 1e-9);
            }
        }
    }
    // Without a profile, the quality chooses it as it always did: 422, 422 LT, 422 Proxy.
    for (quality, profile) in [
        (Quality::High, ProResProfile::Standard),
        (Quality::Medium, ProResProfile::Lt),
        (Quality::Small, ProResProfile::Proxy),
    ] {
        assert_eq!(ProResProfile::of(quality), profile);
        let file = directory.path().join(format!("{quality:?}.mov"));
        let mut writer =
            Writer::create_on(&file, EncoderPath::ProResKs, settings(quality), None).unwrap();
        writer.video(&coloured(width, height, 10)).unwrap();
        writer.finish().unwrap();
        assert!(names_profile(&file, profile), "{quality:?}");
    }
    // Alpha is of 4444 and 4444 XQ alone, and a profile of ProRes of ProRes alone.
    let file = directory.path().join("refused.mov");
    for options in [
        of_prores(Some(ProResProfile::Hq), true),
        of_prores(None, true),
    ] {
        let refused = Writer::create_with(&file, settings(Quality::High), None, &tags, &options)
            .err()
            .unwrap();
        assert_eq!(refused.reason(), "unsupported", "{refused}");
    }
    let hevc = VideoSettings {
        codec: Codec::Hevc,
        ..settings(Quality::High)
    };
    let options = of_prores(Some(ProResProfile::P4444), false);
    let refused = Writer::create_with(&file, hevc, None, &tags, &options)
        .err()
        .unwrap();
    assert_eq!(refused.reason(), "unsupported", "{refused}");
    assert!(!file.exists());
}

/// The compression id that the first frame of `DNxHR` of a file names: a frame of `DNxHR` begins
/// with five bytes of its own, and says its id at byte 40.
fn dnx_cid(path: &Path) -> u32 {
    let bytes = std::fs::read(path).unwrap();
    let at = bytes
        .windows(5)
        .position(|window| window == [0, 0, 2, 0x80, 3])
        .expect("a frame of DNxHR");
    u32::from_be_bytes([
        bytes[at + 40],
        bytes[at + 41],
        bytes[at + 42],
        bytes[at + 43],
    ])
}

/// `DNxHR` in each of its five profiles, in `QuickTime` and in MXF: the file names the profile
/// asked for whatever its quality, its picture is of 4:2:2 in 8 bits (LB, SQ, HQ) or 10 (HQX)
/// or of 4:4:4 in 10 (444), and each row keeps its own chroma, as it was given.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each profile in each container, then the qualities, the sound and the refusals"
)]
fn dnxhr_is_written_in_each_of_its_five_profiles_into_quicktime_and_mxf() {
    let directory = tempfile::tempdir().unwrap();
    let (width, height) = (320, 180);
    let settings = |quality| VideoSettings {
        codec: Codec::DnxHr,
        width,
        height,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality,
    };
    let of_dnx = |profile| VideoOptions {
        dnx: Some(profile),
        ..VideoOptions::default()
    };
    let tags = ColorTags::default();
    for profile in DnxProfile::ALL {
        for leaf in ["mov", "mxf"] {
            let what = format!("{} in .{leaf}", profile.name());
            let file = directory.path().join(format!("{}.{leaf}", profile.name()));
            // Whatever the quality: the profile asked for is the one written.
            let mut writer = Writer::create_on_with(
                &file,
                EncoderPath::Dnx,
                settings(Quality::Small),
                None,
                &tags,
                &of_dnx(profile),
            )
            .unwrap();
            let (format, other) = if profile.is_444() {
                (PictureFormat::P416, PictureFormat::P216)
            } else {
                (PictureFormat::P216, PictureFormat::P416)
            };
            let picture = striped(width, height, format);
            for _ in 0..3 {
                writer.video_native(&picture).unwrap();
            }
            // A picture of the other sampling is not what this profile takes.
            let wrong = striped(width, height, other);
            assert_eq!(
                writer.video_native(&wrong).unwrap_err().reason(),
                "encode",
                "{what}"
            );
            // A picture of 4:2:0 is taken by every profile.
            writer.video(&coloured(width, height, 10)).unwrap();
            assert_eq!(writer.frames(), 4);
            writer.finish().unwrap();

            assert_eq!(dnx_cid(&file), profile.cid(), "{what}");
            let facts = probe(&file).unwrap();
            let video = facts.video.as_ref().unwrap();
            assert_eq!(
                (video.codec.as_str(), video.width, video.height, video.bits),
                ("dnxhd", width, height, profile.bits()),
                "{what}"
            );
            let mut decoder = VideoDecoder::open(&file, Hardware::Off).unwrap();
            // LB keeps the least: its codes come back within 60 of 1023; the others within 12.
            let most = if profile == DnxProfile::Lb { 60 } else { 12 };
            for frame in 0..3 {
                let raw = decoder.decoded_at(frame).unwrap();
                let read = Converter::new().native(&raw).unwrap();
                assert_eq!(
                    (read.format, read.bits, read.alpha),
                    (format, profile.bits(), Alpha::Opaque),
                    "{what}"
                );
                // Its codes as those of 10 bits.
                let ten = |code: u16| {
                    if read.bits >= 10 {
                        code >> (read.bits - 10)
                    } else {
                        code << (10 - read.bits)
                    }
                };
                for y in [0, 1, 88, 89, 178, 179] {
                    let (cb, cr) = if y % 2 == 0 { (CB, CR) } else { (CR, CB) };
                    for x in [2, 100, 317] {
                        let codes = read.ycc(x, y).map(ten);
                        assert!(
                            codes[0].abs_diff(512) <= most
                                && codes[1].abs_diff(cb * 4) <= most
                                && codes[2].abs_diff(cr * 4) <= most,
                            "{what}, frame {frame} at ({x}, {y}): {codes:?}"
                        );
                    }
                }
            }
        }
    }
    // Without a profile, the quality chooses it: HQ, SQ, LB.
    for (quality, profile) in [
        (Quality::High, DnxProfile::Hq),
        (Quality::Medium, DnxProfile::Sq),
        (Quality::Small, DnxProfile::Lb),
    ] {
        assert_eq!(DnxProfile::of(quality), profile);
        let file = directory.path().join(format!("{quality:?}.mov"));
        let mut writer = Writer::create(&file, settings(quality), None).unwrap();
        assert_eq!(writer.encoder(), EncoderPath::Dnx);
        writer.video(&coloured(width, height, 10)).unwrap();
        writer.finish().unwrap();
        assert_eq!(dnx_cid(&file), profile.cid(), "{quality:?}");
    }
    // MXF with its sound, PCM of 24 bits at 48 kHz: five frames, and a fifth of a second.
    let file = directory.path().join("sound.mxf");
    let sound = AudioSettings {
        codec: AudioCodec::PcmS24,
        ..AudioSettings::default()
    };
    let hqx = of_dnx(DnxProfile::Hqx);
    let mut writer =
        Writer::create_with(&file, settings(Quality::High), Some(sound), &tags, &hqx).unwrap();
    let picture = striped(width, height, PictureFormat::P216);
    for frame in 0..5 {
        writer.video_native(&picture).unwrap();
        writer.audio(&tone(frame * 1920, 1920)).unwrap();
    }
    writer.finish().unwrap();
    let facts = probe(&file).unwrap();
    assert_eq!(facts.video.as_ref().unwrap().codec, "dnxhd");
    let audio = facts.audio.unwrap();
    assert_eq!(
        (audio.codec.as_str(), audio.rate, audio.channels),
        ("pcm_s24le", 48000, 2)
    );
    let mut decoder = AudioDecoder::open(&file, None).unwrap();
    let mut instants = 0;
    while let Some(Samples { data, .. }) = decoder.next().unwrap() {
        instants += data.len() / 2;
    }
    assert_eq!(instants, 9600);
    // What they cannot be: DNxHR in MP4, below 256 × 120, or in MXF at a rate that it has not
    // or with sound that it does not hold; another picture in MXF; a profile of DNxHR of
    // another codec.
    let refused = |leaf: &str, video: VideoSettings, audio: Option<AudioSettings>, options| {
        Writer::create_with(&directory.path().join(leaf), video, audio, &tags, &options)
            .err()
            .unwrap_or_else(|| panic!("{leaf} is written"))
            .reason()
    };
    let plain = VideoOptions::default();
    let high = settings(Quality::High);
    assert_eq!(refused("a.mp4", high, None, plain), "unsupported");
    let small = VideoSettings {
        width: 254,
        height: 118,
        ..high
    };
    assert_eq!(refused("b.mov", small, None, plain), "unsupported");
    let slow = VideoSettings {
        rate: Rate { num: 15, den: 1 },
        ..high
    };
    assert_eq!(refused("c.mxf", slow, None, plain), "unsupported");
    let aac = Some(AudioSettings::default());
    assert_eq!(refused("d.mxf", high, aac, plain), "unsupported");
    let prores = VideoSettings {
        codec: Codec::ProRes,
        ..high
    };
    assert_eq!(refused("e.mxf", prores, None, plain), "unsupported");
    assert_eq!(refused("f.mov", prores, None, hqx), "unsupported");
    for leaf in ["a.mp4", "b.mov", "c.mxf", "d.mxf", "e.mxf", "f.mov"] {
        assert!(!directory.path().join(leaf).exists(), "{leaf}");
    }
}

/// What `ffprobe` says of the tracks of subtitles of a file, flat, a line a field, and what
/// `ffmpeg` reads of the first of them, as SRT. None without an ffmpeg.
fn subtitles_said(path: &Path) -> Option<(String, String)> {
    let streams = std::process::Command::new(ffprobe_program()?)
        .args([
            "-v",
            "error",
            "-select_streams",
            "s",
            "-show_entries",
            "stream=codec_name:stream_tags=language,title,handler_name",
            "-of",
            "flat",
        ])
        .arg(path)
        .output()
        .ok()?;
    assert!(streams.status.success(), "{streams:?}");
    let read = std::process::Command::new(support::ffmpeg_program()?)
        .args(["-v", "error", "-i"])
        .arg(path)
        .args(["-map", "0:s:0", "-f", "srt", "-"])
        .output()
        .ok()?;
    assert!(read.status.success(), "{read:?}");
    Some((
        String::from_utf8_lossy(&streams.stdout).into_owned(),
        String::from_utf8_lossy(&read.stdout).replace("\r\n", "\n"),
    ))
}

/// A film holds tracks of subtitles, in MP4 and in `QuickTime`: each with its language and its
/// name, its cues from their frames for their frames, their text as it was given; and its
/// picture is read as it always was. MXF holds none.
#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each file that holds subtitles, then the one that holds none"
)]
fn a_film_holds_tracks_of_subtitles_with_their_language() {
    let directory = tempfile::tempdir().unwrap();
    let cue = |start, length, text: &str| TextCue {
        start,
        length,
        text: text.into(),
    };
    let tracks = Tracks {
        subtitles: vec![
            TextTrack {
                language: Some("en-GB".into()),
                title: Some("English lines".into()),
                // Given out of order, and one of two lines.
                cues: vec![
                    cue(40, 5, "Tom & Jerry <3"),
                    cue(10, 20, "First line\r\nsecond"),
                ],
            },
            TextTrack {
                language: Some("zh".into()),
                title: None,
                cues: vec![cue(0, 25, "第一句")],
            },
        ],
        ..Tracks::default()
    };
    let (tags, plain) = (ColorTags::default(), VideoOptions::default());
    // Chinese by the code that each file has for it.
    for (leaf, codec, encoder, bits, chinese) in [
        ("subs.mov", Codec::ProRes, EncoderPath::ProResKs, 10, "chi"),
        ("subs.mp4", Codec::Av1, EncoderPath::SvtAv1, 8, "zho"),
    ] {
        let video = VideoSettings {
            codec,
            width: 320,
            height: 180,
            rate: Rate { num: 25, den: 1 },
            bits,
            quality: Quality::Small,
        };
        let file = directory.path().join(leaf);
        let mut writer =
            Writer::create_on_with_tracks(&file, encoder, video, &tracks, &tags, &plain).unwrap();
        let picture = coloured(320, 180, 8);
        for _ in 0..50 {
            writer.video(&picture).unwrap();
        }
        assert_eq!(writer.frames(), 50);
        writer.finish().unwrap();
        // The picture is read as it always was: fifty frames of it.
        let facts = probe(&file).unwrap();
        let read = facts.video.as_ref().unwrap();
        assert_eq!(
            (read.codec.as_str(), read.width),
            (codec.name(), 320),
            "{leaf}"
        );
        assert_eq!(gop(&file, 1000).unwrap().packets, 50, "{leaf}");
        // The text of each cue is in the file, its lines parted by a line feed.
        let bytes = std::fs::read(&file).unwrap();
        let has = |text: &str| {
            bytes
                .windows(text.len())
                .any(|window| window == text.as_bytes())
        };
        assert!(
            has("First line\nsecond") && has("Tom & Jerry <3") && has("第一句"),
            "{leaf}"
        );
        assert!(has("English lines"), "{leaf}");
        let Some((streams, read)) = subtitles_said(&file) else {
            continue;
        };
        eprintln!("the subtitles of {leaf}:\n{streams}\n{read}");
        // A .mov holds them as text of QuickTime, which ffmpeg reads back with the font of
        // the entry about each cue: the lines are the same without it.
        let read = read
            .replace("<font face=\"Serif\" size=\"18\">", "")
            .replace("</font>", "");
        let said = |line: &str| streams.contains(line);
        assert!(
            said("streams.stream.0.codec_name=\"mov_text\"")
                && said("streams.stream.1.codec_name=\"mov_text\"")
                && said("streams.stream.0.tags.language=\"eng\""),
            "{leaf}: {streams}"
        );
        assert!(
            said(&format!("streams.stream.1.tags.language=\"{chinese}\"")),
            "{leaf}: {streams}"
        );
        // The first track, as its cues were given: from frame 10 for 20 frames at 25 a second,
        // and from frame 40 for 5.
        assert!(
            read.contains("00:00:00,400 --> 00:00:01,200\nFirst line\nsecond\n")
                && read.contains("00:00:01,600 --> 00:00:01,800\nTom & Jerry <3\n"),
            "{leaf}: {read}"
        );
    }
    // MXF holds no subtitles: refused, and nothing written.
    let dnx = VideoSettings {
        codec: Codec::DnxHr,
        width: 320,
        height: 180,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::Small,
    };
    let file = directory.path().join("subs.mxf");
    let refused = Writer::create_with_tracks(&file, dnx, &tracks, &tags, &plain)
        .err()
        .unwrap();
    assert_eq!(refused.reason(), "unsupported", "{refused}");
    assert!(!file.exists());
}

/// A picture of 640 × 360 in 8 bits whose luma is noise, another at each frame: what no encoder
/// can write in few bits.
fn noisy(frame: i64) -> Picture {
    let mut picture = coloured(640, 360, 8);
    let mut state = 0x9e37_79b9_7f4a_7c15_u64 ^ u64::try_from(frame + 1).unwrap();
    for byte in &mut picture.luma {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        *byte = 16 + u8::try_from(state % 220).unwrap();
    }
    picture
}

/// The timecode that a file says of its picture, as `ffprobe` reads it. None without an ffmpeg.
fn timecode_said(path: &Path) -> Option<String> {
    let output = std::process::Command::new(ffprobe_program()?)
        .args([
            "-v",
            "error",
            "-show_entries",
            "stream_tags=timecode:format_tags=timecode",
            "-of",
            "flat",
        ])
        .arg(path)
        .output()
        .ok()?;
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// Whether a file has a track of timecode.
fn has_timecode_track(path: &Path) -> bool {
    let bytes = std::fs::read(path).unwrap();
    bytes.windows(4).any(|window| window == b"tmcd")
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each thing asked of each encoder in turn"
)]
fn an_encoder_of_the_card_writes_the_rate_the_key_frames_and_the_profile_asked_for() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    let tags = ColorTags::default();
    let settings = |codec, bits| VideoSettings {
        codec,
        width: 640,
        height: 360,
        rate: Rate { num: 25, den: 1 },
        bits,
        quality: Quality::Medium,
    };
    let plain = VideoOptions::default();
    // 50 frames, 2 s, of noise or of numbered pictures, written as `options` ask.
    let written = |name: &str, encoder, video: VideoSettings, options: &VideoOptions, noise| {
        let path = directory.path().join(name);
        let made = Writer::create_on_with(&path, encoder, video, None, &tags, options);
        let mut writer = match made {
            Ok(writer) => writer,
            // An encoder may lack what is asked (B-frames, of some cards): it says so.
            Err(error) => {
                assert_eq!(error.reason(), "encode", "{name}: {error}");
                eprintln!("{name}: {error}");
                return None;
            }
        };
        let mut picture = coloured(640, 360, video.bits);
        for frame in 0..50 {
            if noise {
                writer.video(&noisy(frame)).unwrap();
            } else {
                stamp(&mut picture, frame);
                writer.video(&picture).unwrap();
            }
        }
        writer.finish().unwrap();
        Some(path)
    };
    for encoder in encoders(Codec::H264) {
        let h264 = settings(Codec::H264, 8);
        let name = |what: &str| format!("{encoder}-{what}.mp4");
        // By quality, noise takes what bits it takes; by a mean of 1 Mb/s and at most
        // 1.5 Mb/s, about 2 s of that: far less, and no more than its most allows.
        let by_quality = written(&name("quality"), encoder, h264, &plain, true).unwrap();
        let rated = VideoOptions {
            bit_rate: Some(BitRate {
                mean: 1_000_000,
                most: 1_500_000,
            }),
            ..plain
        };
        let by_rate = written(&name("rate"), encoder, h264, &rated, true).unwrap();
        let size = |path: &Path| std::fs::metadata(path).unwrap().len();
        eprintln!(
            "{encoder}: {} bytes by quality, {} by a rate of 1 Mb/s",
            size(&by_quality),
            size(&by_rate)
        );
        assert!(size(&by_rate) * 2 < size(&by_quality), "{encoder}");
        // 2 s at the most, and as much again for what an encoder overshoots at its start.
        assert!(size(&by_rate) < 2 * 2 * 1_500_000 / 8, "{encoder}");
        assert!(size(&by_rate) > 2 * 1_000_000 / 8 / 4, "{encoder}");
        assert_eq!(probe(&by_rate).unwrap().video.unwrap().codec, "h264");
        // A key frame every 2 s where nothing is asked: 50 frames have one; every 10 frames,
        // five.
        let numbered = written(&name("plain"), encoder, h264, &plain, false).unwrap();
        assert_eq!(gop(&numbered, 1000).unwrap().keys, 1, "{encoder}");
        assert!(!has_timecode_track(&numbered), "{encoder}");
        let keyed = VideoOptions {
            key_interval: Some(10),
            ..plain
        };
        let often = written(&name("keys"), encoder, h264, &keyed, false).unwrap();
        let found = gop(&often, 1000).unwrap();
        assert_eq!((found.packets, found.keys), (50, 5), "{encoder}");
        // Every frame is still there, in its order.
        let mut decoder = VideoDecoder::open(&often, Hardware::Off).unwrap();
        for frame in 0..50 {
            let picture = decoder.next().unwrap().unwrap();
            assert_eq!(
                number_in(&picture.luma, picture.luma_stride, picture.bits),
                Some(frame),
                "{encoder}"
            );
        }
        // No B-frames where none are allowed; some where two are, of an encoder that has them.
        let none = VideoOptions {
            b_frames: Some(0),
            ..plain
        };
        let straight = written(&name("b0"), encoder, h264, &none, true).unwrap();
        assert!(!gop(&straight, 1000).unwrap().b_frames, "{encoder}");
        let two = VideoOptions {
            b_frames: Some(2),
            ..plain
        };
        if let Some(between) = written(&name("b2"), encoder, h264, &two, true) {
            assert!(gop(&between, 1000).unwrap().b_frames, "{encoder}");
        }
        // The profile asked for, where ffprobe is there to read it.
        for (profile, said) in [
            (Profile::Baseline, "Baseline"),
            (Profile::Main, "Main"),
            (Profile::High, "High"),
        ] {
            let options = VideoOptions {
                profile: Some(profile),
                ..plain
            };
            let leaf = name(&format!("{profile:?}"));
            let Some(path) = written(&leaf, encoder, h264, &options, false) else {
                continue;
            };
            if let Some(probed) = probed(&path) {
                assert!(
                    probed.contains(&format!("profile=\"{said}\""))
                        || probed.contains(&format!("profile=\"Constrained {said}\"")),
                    "{encoder} {profile:?}: {probed}"
                );
            }
        }
        // The timecode of the first frame, in a track of the file.
        let timed = VideoOptions {
            timecode: Some(Timecode {
                hours: 1,
                minutes: 2,
                seconds: 3,
                frames: 4,
                drop_frame: false,
            }),
            ..plain
        };
        let path = written(&name("timecode"), encoder, h264, &timed, false).unwrap();
        assert!(has_timecode_track(&path), "{encoder}");
        if let Some(said) = timecode_said(&path) {
            assert!(
                said.contains("timecode=\"01:02:03:04\""),
                "{encoder}: {said}"
            );
        }
    }
    for encoder in hevc_encoders() {
        for (bits, profile, said) in [(8, Profile::Main, "Main"), (10, Profile::Main10, "Main 10")]
        {
            let options = VideoOptions {
                profile: Some(profile),
                key_interval: Some(25),
                ..plain
            };
            let leaf = format!("{encoder}-{profile:?}.mp4");
            let hevc = settings(Codec::Hevc, bits);
            let path = written(&leaf, encoder, hevc, &options, false).unwrap();
            assert_eq!(gop(&path, 1000).unwrap().keys, 2, "{encoder}");
            if let Some(probed) = probed(&path) {
                assert!(
                    probed.contains(&format!("profile=\"{said}\"")),
                    "{encoder} {profile:?}: {probed}"
                );
            }
        }
    }
    // ProRes says its timecode in QuickTime, dropping frames at 29.97 frames a second.
    let prores = VideoSettings {
        rate: Rate {
            num: 30000,
            den: 1001,
        },
        ..settings(Codec::ProRes, 10)
    };
    let timed = VideoOptions {
        timecode: Some(Timecode {
            hours: 0,
            minutes: 59,
            seconds: 59,
            frames: 28,
            drop_frame: true,
        }),
        ..plain
    };
    let path = written("timecode.mov", EncoderPath::ProResKs, prores, &timed, false).unwrap();
    assert!(has_timecode_track(&path));
    if let Some(said) = timecode_said(&path) {
        assert!(said.contains("timecode=\"00:59:59;28\""), "{said}");
    }
    let path = written("plain.mov", EncoderPath::ProResKs, prores, &plain, false).unwrap();
    assert!(!has_timecode_track(&path));
    // What a codec cannot have is refused before a file is made.
    let refused = directory.path().join("refused.mov");
    let keyed = VideoOptions {
        key_interval: Some(10),
        ..plain
    };
    let error = Writer::create_with(&refused, prores, None, &tags, &keyed)
        .err()
        .unwrap();
    assert_eq!(error.reason(), "unsupported", "{error}");
    assert!(!refused.exists());
    // An encoder is found by the name that libav has for it, of its codec alone.
    assert_eq!(
        EncoderPath::named("hevc_nvenc", Codec::Hevc),
        Some(EncoderPath::Nvenc)
    );
    assert_eq!(
        EncoderPath::named("prores_ks", Codec::ProRes),
        Some(EncoderPath::ProResKs)
    );
    assert_eq!(EncoderPath::named("hevc_nvenc", Codec::H264), None);
    assert_eq!(EncoderPath::named("libx264", Codec::H264), None);
}

/// AV1 in 8 and in 10 bits, by each of its encoders that opens here (SVT-AV1, of the
/// processor, on every machine): every frame is there with its number, in MP4, its index
/// before its data; `QuickTime` takes none of it.
#[test]
fn av1_of_8_and_10_bits_is_written_and_read_back_frame_by_frame() {
    let _one = one_at_a_time();
    let found = encoders_for(Codec::Av1);
    eprintln!("AV1 opens with {found:?}");
    assert!(found.contains(&EncoderPath::SvtAv1), "{found:?}");
    let directory = tempfile::tempdir().unwrap();
    let rate = Rate { num: 30, den: 1 };
    for encoder in found {
        for bits in [8, 10] {
            let file = directory.path().join(format!("{encoder:?}-{bits}.mp4"));
            written_and_read(&file, encoder, Codec::Av1, bits, bits, rate);
        }
    }
    let settings = VideoSettings {
        codec: Codec::Av1,
        width: 640,
        height: 360,
        rate,
        bits: 8,
        quality: Quality::Medium,
    };
    let refused = Writer::create(&directory.path().join("av1.mov"), settings, None)
        .err()
        .unwrap();
    assert_eq!(refused.reason(), "unsupported", "{refused}");
    // A key frame as often as is asked, of each encoder; and a rate of bits that SVT-AV1 aims
    // at, far below what noise takes at its quality.
    let tags = ColorTags::default();
    for encoder in encoders_for(Codec::Av1) {
        let keyed = VideoOptions {
            key_interval: Some(10),
            ..VideoOptions::default()
        };
        let file = directory.path().join(format!("{encoder:?}-keys.mp4"));
        let mut writer =
            Writer::create_on_with(&file, encoder, settings, None, &tags, &keyed).unwrap();
        let mut picture = coloured(640, 360, 8);
        for frame in 0..30 {
            stamp(&mut picture, frame);
            writer.video(&picture).unwrap();
        }
        writer.finish().unwrap();
        let found = gop(&file, 1000).unwrap();
        assert_eq!((found.packets, found.keys), (30, 3), "{encoder}");
    }
    let rated = VideoOptions {
        bit_rate: Some(BitRate {
            mean: 1_000_000,
            most: 1_500_000,
        }),
        ..VideoOptions::default()
    };
    let size = |options: &VideoOptions, leaf: &str| {
        let file = directory.path().join(leaf);
        let encoder = EncoderPath::SvtAv1;
        let mut writer =
            Writer::create_on_with(&file, encoder, settings, None, &tags, options).unwrap();
        for frame in 0..50 {
            writer.video(&noisy(frame)).unwrap();
        }
        writer.finish().unwrap();
        std::fs::metadata(&file).unwrap().len()
    };
    let (by_quality, by_rate) = (
        size(&VideoOptions::default(), "svt-quality.mp4"),
        size(&rated, "svt-rate.mp4"),
    );
    eprintln!("svt_av1: {by_quality} bytes by quality, {by_rate} by a rate of 1 Mb/s");
    assert!(by_rate * 2 < by_quality && by_rate < 2 * 2 * 1_500_000 / 8);
}

/// Media Foundation, where Windows has it (its H.264 on every Windows but the editions without
/// media; its HEVC where the hardware has a transform for it): every frame is there with its
/// number, in H.264 High or HEVC Main of 8 bits, a key frame as often as is asked; and it
/// refuses 10 bits, which the export then writes otherwise.
#[test]
fn media_foundation_writes_h264_and_hevc_of_8_bits_where_windows_has_it() {
    let _one = one_at_a_time();
    let mf = EncoderPath::MediaFoundation;
    let directory = tempfile::tempdir().unwrap();
    let rate = Rate { num: 30, den: 1 };
    let mut wrote = Vec::new();
    for codec in [Codec::H264, Codec::Hevc] {
        let found = encoders_for(codec);
        // Tried last, after the encoders of the card.
        assert!(
            !found[..found.len().saturating_sub(1)].contains(&mf),
            "{found:?}"
        );
        if !found.contains(&mf) {
            eprintln!("Media Foundation does not open for {codec:?} here");
            continue;
        }
        wrote.push(codec);
        let file = directory.path().join(format!("mf-{}.mp4", codec.name()));
        written_and_read(&file, mf, codec, 8, 8, rate);
        if let Some(said) = probed(&file) {
            let profile = if codec == Codec::H264 { "High" } else { "Main" };
            assert!(said.contains(&format!("profile=\"{profile}\"")), "{said}");
            assert!(said.contains("color_space=\"bt709\""), "{said}");
        }
        // 60 frames at 30 a second: a key frame every 2 s, or every 15 frames where asked.
        assert_eq!(gop(&file, 1000).unwrap().keys, 1, "{codec:?}");
        let settings = VideoSettings {
            codec,
            width: 1280,
            height: 720,
            rate,
            bits: 8,
            quality: Quality::Medium,
        };
        let keyed = VideoOptions {
            key_interval: Some(15),
            ..VideoOptions::default()
        };
        let file = directory
            .path()
            .join(format!("mf-keys-{}.mp4", codec.name()));
        let tags = ColorTags::default();
        let mut writer = Writer::create_on_with(&file, mf, settings, None, &tags, &keyed).unwrap();
        let mut picture = coloured(1280, 720, 8);
        for frame in 0..60 {
            stamp(&mut picture, frame);
            writer.video(&picture).unwrap();
        }
        writer.finish().unwrap();
        let found = gop(&file, 1000).unwrap();
        assert_eq!((found.packets, found.keys), (60, 4), "{codec:?}");
        // 10 bits are not its own: it does not open for them.
        let ten = VideoSettings {
            bits: 10,
            ..settings
        };
        if codec == Codec::Hevc {
            assert!(!clavilux_media::opens(mf, &ten, &VideoOptions::default()));
        }
    }
    eprintln!("Media Foundation wrote {wrote:?}");
    if cfg!(windows) && !has_media_foundation() {
        eprintln!("skipped: this Windows has no Media Foundation, and so no H.264 of its own");
        return;
    }
    // Windows has its H.264 of its own.
    assert!(wrote.contains(&Codec::H264) || !cfg!(windows));
}

/// Whether Windows has Media Foundation itself: the library that libav loads it from, which the
/// editions without media (an N edition without the Media Feature Pack, a server without the
/// feature) do not have.
fn has_media_foundation() -> bool {
    let windows = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Path::new(&windows)
        .join("System32")
        .join("mfplat.dll")
        .is_file()
}

/// VideoToolbox allowed the processor, on macOS, after the graphics: every frame is there with
/// its number, in H.264 of 8 bits and HEVC of 10, as the graphics writes them. H.264 wider than
/// the graphics of a Mac encodes opens with it alone, and the writer, which chooses as an export
/// chooses, writes every frame of it with Apple's encoder on the processor and with no encoder
/// before it. So every Mac writes H.264 and HEVC of its own, with the graphics or without, as
/// Windows writes H.264.
#[cfg(target_os = "macos")]
#[test]
fn videotoolbox_allowed_the_processor_writes_what_the_graphics_of_a_mac_does_not() {
    let _one = one_at_a_time();
    let software = EncoderPath::VideoToolboxSoftware;
    let directory = tempfile::tempdir().unwrap();
    let rate = Rate { num: 25, den: 1 };
    for (codec, bits) in [(Codec::H264, 8), (Codec::Hevc, 10)] {
        // Tried last, after the graphics; and it opens on every Mac.
        let found = encoders_for(codec);
        assert_eq!(found.last(), Some(&software), "{codec:?}: {found:?}");
        let file = directory.path().join(format!("sw-{}.mp4", codec.name()));
        written_and_read(&file, software, codec, bits, bits, rate);
    }
    // 4352 wide: more than the 4096 that the encoder of H.264 of the graphics takes. So the
    // graphics, which is not allowed the processor, does not open for it, and the encoder on
    // the processor is the only one that does.
    let wide = VideoSettings {
        codec: Codec::H264,
        width: 4352,
        height: 256,
        rate,
        bits: 8,
        quality: Quality::Medium,
    };
    let plain = VideoOptions::default();
    let found = clavilux_media::encoders_for_picture(&wide, &plain);
    assert_eq!(
        found,
        [software],
        "H.264 of 4352 × 256 opens with {found:?}"
    );
    let file = directory.path().join("wide.mp4");
    let tags = ColorTags::default();
    let mut writer = Writer::create_with(&file, wide, None, &tags, &plain).unwrap();
    assert_eq!(writer.encoder(), software);
    assert!(writer.fallbacks().is_empty(), "{:?}", writer.fallbacks());
    let mut picture = coloured(4352, 256, 8);
    for frame in 0..30 {
        stamp(&mut picture, frame);
        writer.video(&picture).unwrap();
    }
    writer.finish().unwrap();
    let video = probe(&file).unwrap().video.unwrap();
    assert_eq!(
        (video.codec.as_str(), video.width, video.height),
        ("h264", 4352, 256)
    );
    let mut decoder = VideoDecoder::open(&file, Hardware::Off).unwrap();
    for frame in 0..30 {
        let picture = decoder.next().unwrap().unwrap();
        let number = number_in(&picture.luma, picture.luma_stride, picture.bits);
        assert_eq!(number, Some(frame), "frame {frame} of {}", file.display());
    }
    assert!(decoder.next().unwrap().is_none());
}

#[test]
fn the_first_encoder_that_opens_writes_the_file() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("first.mov");
    let settings = VideoSettings {
        codec: Codec::Hevc,
        width: 640,
        height: 360,
        rate: Rate { num: 25, den: 1 },
        bits: 8,
        quality: Quality::Small,
    };
    if let Some(&first) = encoders(Codec::Hevc).first() {
        let writer = Writer::create(&file, settings, None).unwrap();
        assert_eq!(writer.encoder(), first);
        writer.finish().unwrap();
    } else {
        let error = Writer::create(&file, settings, None).err().unwrap();
        assert_eq!(error.reason(), "no_encoder", "{error}");
    }
}

/// The samples of a tone of 1 kHz at 48 kHz in stereo, at half of full scale, from `start`.
fn tone(start: usize, count: usize) -> Vec<f32> {
    (start..start + count)
        .flat_map(|sample| {
            #[allow(clippy::cast_precision_loss)]
            let phase = 2.0 * std::f64::consts::PI * 1000.0 * sample as f64 / 48000.0;
            #[allow(clippy::cast_possible_truncation)]
            let value = (0.5 * phase.sin()) as f32;
            [value, value]
        })
        .collect()
}

#[test]
fn a_tone_of_1_khz_is_read_back_at_1_khz() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    // H.264 in MP4 where it can be written, else ProRes in QuickTime.
    let (codec, file) = if encoders(Codec::H264).is_empty() {
        (Codec::ProRes, directory.path().join("tone.mov"))
    } else {
        (Codec::H264, directory.path().join("tone.mp4"))
    };
    let settings = VideoSettings {
        codec,
        width: 640,
        height: 360,
        rate: Rate { num: 25, den: 1 },
        bits: 8,
        quality: Quality::Medium,
    };
    let mut writer = Writer::create(&file, settings, Some(AudioSettings::default())).unwrap();
    let mut picture = coloured(640, 360, 8);
    // 2 s of each, the sound in runs of a length that no frame of AAC has.
    let mut sent = 0;
    for frame in 0..50 {
        stamp(&mut picture, frame);
        writer.video(&picture).unwrap();
        let until = usize::try_from(frame + 1).unwrap() * 1920;
        while sent < until {
            let count = 777.min(until - sent);
            writer.audio(&tone(sent, count)).unwrap();
            sent += count;
        }
    }
    writer.finish().unwrap();

    let facts = probe(&file).unwrap();
    let audio = facts.audio.unwrap();
    assert_eq!((audio.rate, audio.channels), (48000, 2));
    assert_eq!(audio.codec, "aac");

    let mut decoder = AudioDecoder::open(&file, None).unwrap();
    let mut data = Vec::new();
    let mut first = None;
    while let Some(Samples { start, data: run }) = decoder.next().unwrap() {
        first.get_or_insert(start);
        data.extend(run);
    }
    let instants = data.len() / 2;
    eprintln!("{instants} instants from {first:?}");
    assert!(first.unwrap().abs() <= 1, "{first:?}");
    // libav decodes the padding of the last frame of AAC too: up to a frame more.
    assert!((96000..=96000 + 1024).contains(&instants), "{instants}");
    // Rising crossings of zero in the second in the middle: a thousand.
    let left: Vec<f32> = data.iter().step_by(2).copied().collect();
    let crossings = left[24000..72000]
        .windows(2)
        .filter(|pair| pair[0] < 0.0 && pair[1] >= 0.0)
        .count();
    assert!(crossings.abs_diff(1000) <= 2, "{crossings}");
    let peak = left[24000..72000]
        .iter()
        .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
    assert!((0.45..0.55).contains(&peak), "{peak}");
}

#[test]
fn a_writer_may_be_sent_to_another_thread() {
    fn sent<T: Send>() {}
    sent::<Writer>();
}

#[test]
fn a_file_named_part_is_written_as_the_container_named_before_it() {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("cut.mov.part");
    let settings = VideoSettings {
        codec: Codec::ProRes,
        width: 640,
        height: 360,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::Small,
    };
    let mut writer = Writer::create(&file, settings, None).unwrap();
    let mut picture = coloured(640, 360, 10);
    for frame in 0..5 {
        stamp(&mut picture, frame);
        writer.video(&picture).unwrap();
    }
    writer.finish().unwrap();
    let video = probe(&file).unwrap().video.unwrap();
    assert_eq!((video.codec.as_str(), video.width), ("prores", 640));
}

#[test]
fn what_cannot_be_written_is_refused() {
    let directory = tempfile::tempdir().unwrap();
    let settings = VideoSettings {
        codec: Codec::ProRes,
        width: 640,
        height: 360,
        rate: Rate { num: 25, den: 1 },
        bits: 10,
        quality: Quality::High,
    };
    let refused = |name: &str, settings: VideoSettings| {
        Writer::create(&directory.path().join(name), settings, None)
            .err()
            .unwrap()
    };
    // ProRes in MP4; a container that is neither MP4 nor QuickTime; H.264 of 10 bits.
    assert_eq!(refused("a.mp4", settings).reason(), "unsupported");
    assert_eq!(refused("a.avi", settings).reason(), "unsupported");
    let h264 = VideoSettings {
        codec: Codec::H264,
        ..settings
    };
    assert_eq!(refused("b.mp4", h264).reason(), "unsupported");
    let odd = VideoSettings {
        width: 641,
        ..settings
    };
    assert_eq!(refused("c.mov", odd).reason(), "unsupported");
    // A folder that is not there.
    let error = Writer::create(&directory.path().join("no/d.mov"), settings, None)
        .err()
        .unwrap();
    assert_eq!(error.reason(), "write", "{error}");
    // Sound that AAC does not take: the sound is refused, not each encoder of the picture.
    let error = Writer::create(
        &directory.path().join("f.mov"),
        settings,
        Some(AudioSettings {
            rate: 7,
            ..AudioSettings::default()
        }),
    )
    .err()
    .unwrap();
    assert_eq!(error.reason(), "encode", "{error}");
    assert!(error.to_string().contains("aac"), "{error}");

    // A picture of another size than the file's.
    let mut writer = Writer::create(&directory.path().join("e.mov"), settings, None).unwrap();
    let error = writer.video(&coloured(320, 180, 10)).err().unwrap();
    assert_eq!(error.reason(), "encode", "{error}");
    // Sound, where the file has none.
    let error = writer.audio(&tone(0, 100)).err().unwrap();
    assert_eq!(error.reason(), "encode", "{error}");
    writer.finish().unwrap();
}

/// How fast each encoder of the graphics card writes 1080p and 4K: run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "a measurement, not a test"]
fn measure_the_encoders() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    for (codec, bits) in [
        (Codec::H264, 8),
        (Codec::Hevc, 8),
        (Codec::Hevc, 10),
        (Codec::ProRes, 10),
    ] {
        for (width, height) in [(1920, 1080), (3840, 2160)] {
            let settings = VideoSettings {
                codec,
                width,
                height,
                rate: Rate { num: 30, den: 1 },
                bits,
                quality: Quality::Medium,
            };
            // A 720p 8-bit probe can succeed even when the requested picture is refused.
            let found = clavilux_media::encoders_for_picture(&settings, &VideoOptions::default());
            if codec == Codec::ProRes {
                assert!(!found.is_empty(), "No encoder for {settings:?}");
            } else if gpu_required() {
                assert!(
                    found.contains(&REQUIRED),
                    "{REQUIRED:?} unavailable for {settings:?}"
                );
            } else if found.is_empty() {
                eprintln!("No encoder for {settings:?}");
            }
            for encoder in found {
                let file = directory.path().join(format!("{encoder:?}-{width}.mov"));
                let mut writer = Writer::create_on(&file, encoder, settings, None).unwrap();
                let mut picture = coloured(width, height, bits);
                let started = Instant::now();
                for frame in 0..240 {
                    stamp(&mut picture, frame);
                    writer.video(&picture).unwrap();
                }
                writer.finish().unwrap();
                let seconds = started.elapsed().as_secs_f64();
                eprintln!(
                    "{codec:?} {bits} bits {width}×{height} with {encoder:?}: {:.0} frames a second",
                    240.0 / seconds
                );
            }
        }
    }
}

/// The `ffprobe` beside the ffmpeg of the tests. None without an ffmpeg.
fn ffprobe_program() -> Option<String> {
    let ffmpeg = support::ffmpeg_program()?;
    let (folder, leaf) = match ffmpeg.rfind(['/', '\\']) {
        Some(at) => ffmpeg.split_at(at + 1),
        None => ("", ffmpeg),
    };
    Some(format!("{folder}{}", leaf.replace("ffmpeg", "ffprobe")))
}

/// What `ffprobe` says of the picture of a file: its colours and its side data, flat, a line a
/// field (`streams.stream.0.color_transfer="smpte2084"`). None without an ffmpeg.
fn probed(path: &Path) -> Option<String> {
    let output = std::process::Command::new(ffprobe_program()?)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=codec_name,profile,pix_fmt,color_range,color_space,color_transfer,\
             color_primaries:stream_side_data",
            "-of",
            "flat",
        ])
        .arg(path)
        .output()
        .ok()?;
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What `ffprobe` says of the first frame of the stream of the picture of a file, taken out of
/// the file as it is coded (`format` `hevc`: Annex B; `ivf` for AV1) so that nothing of the file
/// (its `colr`, `mdcv` and `clli`) is read with it: the colours and the side data that the
/// stream itself says, in the VUI and SEI of HEVC or the sequence header and metadata of AV1.
/// None without an ffmpeg.
fn stream_said(path: &Path, format: &str) -> Option<String> {
    let ffmpeg = support::ffmpeg_program()?;
    let raw = path.with_extension(format);
    let copied = std::process::Command::new(ffmpeg)
        .args(["-v", "error", "-y", "-i"])
        .arg(path)
        .args(["-map", "0:v:0", "-c", "copy", "-f", format])
        .arg(&raw)
        .output()
        .ok()?;
    assert!(copied.status.success(), "{copied:?}");
    let output = std::process::Command::new(ffprobe_program()?)
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-read_intervals",
            "%+#1",
            "-show_frames",
            "-show_entries",
            "frame=color_range,color_space,color_transfer,color_primaries:frame_side_data",
            "-of",
            "flat",
        ])
        .arg(&raw)
        .output()
        .ok()?;
    assert!(output.status.success(), "{output:?}");
    Some(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// What the header of the first frame of a file of `ProRes` says: who made it (its creator,
/// four letters), and the primaries, the transfer and the matrix of its colours, as H.273
/// numbers them. A frame is its size, `icpf`, and then its header: its size (2 bytes), its
/// version (2), its creator (4), its width and height (2 each), its flags (1), a byte kept, and
/// the three of its colours.
fn prores_header(path: &Path) -> ([u8; 4], [u8; 3]) {
    let bytes = std::fs::read(path).unwrap();
    let at = bytes
        .windows(4)
        .position(|window| window == b"icpf")
        .expect("a frame of ProRes");
    let header = &bytes[at + 4..at + 21];
    (
        [header[4], header[5], header[6], header[7]],
        [header[14], header[15], header[16]],
    )
}

/// The number that `ffprobe` says of `key` as a fraction (`red_x="34000/50000"`).
fn ratio(said: &str, key: &str) -> f64 {
    let after = said
        .split(&format!("{key}=\""))
        .nth(1)
        .unwrap_or_else(|| panic!("no {key} in {said}"));
    let (above, rest) = after.split_once('/').unwrap();
    let below = rest.split('"').next().unwrap();
    above.parse::<f64>().unwrap() / below.parse::<f64>().unwrap()
}

/// The encoders of HEVC that open here; NVENC (VideoToolbox on macOS) must be among them where
/// the graphics card is required.
fn hevc_encoders() -> Vec<EncoderPath> {
    let mut found = encoders_for(Codec::Hevc);
    found.retain(|encoder| !encoder.is_fallback());
    assert!(
        found.contains(&REQUIRED) || !gpu_required(),
        "{REQUIRED} is required"
    );
    found
}

#[test]
#[allow(
    clippy::too_many_lines,
    reason = "each encoder in turn: its file, then its stream"
)]
fn a_file_says_the_colours_and_the_light_of_hdr_that_it_is_written_with() {
    use clavilux_media::{ColorTags, ContentLight, Mastering};
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    let pq = ColorTags {
        primaries: 9,
        transfer: 16,
        matrix: 9,
        full_range: false,
        mastering: Some(Mastering {
            primaries: [[0.68, 0.32], [0.265, 0.69], [0.15, 0.06]],
            white: [0.3127, 0.329],
            min_nits: 0.0001,
            max_nits: 1000.0,
        }),
        light: None,
    };
    let hlg = ColorTags {
        transfer: 18,
        mastering: None,
        ..pq
    };
    let mut cases = vec![
        (
            "pq.mov".to_owned(),
            Codec::ProRes,
            pq,
            EncoderPath::ProResKs,
        ),
        (
            "hlg.mov".to_owned(),
            Codec::ProRes,
            hlg,
            EncoderPath::ProResKs,
        ),
    ];
    // Every encoder of HEVC that opens here: each writes the mastering display into its stream.
    for encoder in hevc_encoders() {
        cases.push((format!("pq-{encoder}.mp4"), Codec::Hevc, pq, encoder));
        cases.push((format!("hlg-{encoder}.mp4"), Codec::Hevc, hlg, encoder));
    }
    // And every encoder of AV1 that opens here: those of the card, and SVT-AV1.
    for encoder in encoders_for(Codec::Av1) {
        cases.push((format!("pq-av1-{encoder}.mp4"), Codec::Av1, pq, encoder));
        cases.push((format!("hlg-av1-{encoder}.mp4"), Codec::Av1, hlg, encoder));
    }
    for (name, codec, tags, encoder) in cases {
        let path = directory.path().join(&name);
        let settings = VideoSettings {
            codec,
            width: 320,
            height: 180,
            rate: Rate { num: 25, den: 1 },
            bits: 10,
            quality: Quality::Medium,
        };
        let mut writer = Writer::create_tagged_on(&path, encoder, settings, None, &tags).unwrap();
        for _ in 0..5 {
            writer.video(&coloured(320, 180, 10)).unwrap();
        }
        if tags.mastering.is_some() {
            writer
                .set_content_light(ContentLight {
                    max_cll: 812,
                    max_fall: 123,
                })
                .unwrap();
        }
        writer.finish().unwrap();
        // The header of each frame of ProRes says the colours of the file, read with no ffmpeg;
        // and that libav made it.
        if codec == Codec::ProRes {
            let (creator, colours) = prores_header(&path);
            assert_eq!(colours, [9, tags.transfer, 9], "{name}");
            assert_eq!(&creator, b"Lavc", "{name}");
        }
        let Some(said) = probed(&path) else {
            continue;
        };
        let has = |line: &str| said.contains(line);
        let transfer = if tags.transfer == 16 {
            "smpte2084"
        } else {
            "arib-std-b67"
        };
        assert!(
            has("color_primaries=\"bt2020\"")
                && has(&format!("color_transfer=\"{transfer}\""))
                && has("color_space=\"bt2020nc\"")
                && has("color_range=\"tv\""),
            "{name}: {said}"
        );
        if codec == Codec::Hevc {
            assert!(has("profile=\"Main 10\""), "{name}: {said}");
        }
        if tags.mastering.is_some() {
            assert!(
                has("Mastering display metadata")
                    && has("max_luminance=\"10000000/10000\"")
                    && has("red_x=\"34000/50000\"")
                    && has("white_point_y=\"16450/50000\""),
                "{name}: {said}"
            );
            assert!(
                has("Content light level metadata")
                    && has("max_content=812")
                    && has("max_average=123"),
                "{name}: {said}"
            );
        } else {
            assert!(!has("Mastering display"), "{name}: {said}");
        }
        // The stream of HEVC by itself, without the file about it: its VUI says the colours,
        // and of PQ its SEI the mastering display, whichever encoder wrote it; the light of
        // the content is known only once every frame is written, so the stream does not say it.
        if matches!(codec, Codec::Hevc | Codec::Av1) {
            let format = if codec == Codec::Hevc { "hevc" } else { "ivf" };
            let said = stream_said(&path, format).unwrap();
            eprintln!("the stream of {name} says:\n{said}");
            let has = |line: &str| said.contains(line);
            assert!(
                has("color_primaries=\"bt2020\"")
                    && has(&format!("color_transfer=\"{transfer}\""))
                    && has("color_space=\"bt2020nc\"")
                    && has("color_range=\"tv\""),
                "the stream of {name}: {said}"
            );
            if tags.mastering.is_some() && codec == Codec::Av1 && !has("Mastering display metadata")
            {
                // The stream of AV1 says the mastering display where its encoder writes the
                // metadata OBU. NVENC of FFmpeg 8.1 writes none: the file alone says it, which
                // was checked above.
                eprintln!("the stream of {name} says no mastering display: its file alone does");
            } else if tags.mastering.is_some() && codec == Codec::Av1 {
                // AV1 keeps them as binary fractions: the same numbers, to its steps.
                for (key, wanted, within) in [
                    ("red_x", 0.68, 1e-4),
                    ("red_y", 0.32, 1e-4),
                    ("green_x", 0.265, 1e-4),
                    ("green_y", 0.69, 1e-4),
                    ("blue_x", 0.15, 1e-4),
                    ("blue_y", 0.06, 1e-4),
                    ("white_point_x", 0.3127, 1e-4),
                    ("white_point_y", 0.329, 1e-4),
                    ("max_luminance", 1000.0, 0.01),
                    ("min_luminance", 0.0001, 1e-4),
                ] {
                    let got = ratio(&said, key);
                    assert!(
                        (got - wanted).abs() <= within,
                        "the stream of {name}: {key} is {got}, not {wanted}"
                    );
                }
            } else if tags.mastering.is_some() {
                assert!(
                    has("Mastering display metadata")
                        && has("max_luminance=\"10000000/10000\"")
                        && has("min_luminance=\"1/10000\"")
                        && has("red_x=\"34000/50000\"")
                        && has("green_y=\"34500/50000\"")
                        && has("blue_x=\"7500/50000\"")
                        && has("white_point_y=\"16450/50000\""),
                    "the stream of {name}: {said}"
                );
            } else {
                assert!(!has("Mastering display"), "the stream of {name}: {said}");
            }
            assert!(!has("Content light level"), "the stream of {name}: {said}");
        }
    }
}

/// A file of SDR says BT.709 of limited range, as it always did, and now on each frame of
/// `ProRes` too, whose header said nothing of its colours; and no side data of HDR, in the file
/// or in the stream.
#[test]
fn a_file_of_sdr_says_bt_709_and_nothing_of_hdr() {
    let _one = one_at_a_time();
    let directory = tempfile::tempdir().unwrap();
    let mut cases = vec![(Codec::ProRes, EncoderPath::ProResKs, 10)];
    for encoder in hevc_encoders() {
        cases.push((Codec::Hevc, encoder, 8));
        cases.push((Codec::Hevc, encoder, 10));
    }
    for encoder in encoders(Codec::H264) {
        cases.push((Codec::H264, encoder, 8));
    }
    for encoder in encoders_for(Codec::Av1) {
        cases.push((Codec::Av1, encoder, 8));
        cases.push((Codec::Av1, encoder, 10));
    }
    for (codec, encoder, bits) in cases {
        let leaf = if codec == Codec::ProRes { "mov" } else { "mp4" };
        let name = format!("sdr-{}-{encoder}-{bits}.{leaf}", codec.name());
        let path = directory.path().join(&name);
        let settings = VideoSettings {
            codec,
            width: 320,
            height: 180,
            rate: Rate { num: 25, den: 1 },
            bits,
            quality: Quality::Medium,
        };
        let mut writer = Writer::create_on(&path, encoder, settings, None).unwrap();
        for _ in 0..5 {
            writer.video(&coloured(320, 180, bits)).unwrap();
        }
        writer.finish().unwrap();
        if codec == Codec::ProRes {
            // FFmpeg's encoder says that it made the frame: not Apple's (`apl0`).
            assert_eq!(prores_header(&path), (*b"Lavc", [1, 1, 1]), "{name}");
            let bytes = std::fs::read(&path).unwrap();
            assert!(!bytes.windows(4).any(|window| window == b"apl0"), "{name}");
        }
        let Some(said) = probed(&path) else {
            continue;
        };
        let has = |line: &str| said.contains(line);
        assert!(
            has("color_primaries=\"bt709\"")
                && has("color_transfer=\"bt709\"")
                && has("color_space=\"bt709\"")
                && has("color_range=\"tv\""),
            "{name}: {said}"
        );
        assert!(
            !has("Mastering display") && !has("Content light level"),
            "{name}: {said}"
        );
        if matches!(codec, Codec::Hevc | Codec::Av1) {
            let format = if codec == Codec::Hevc { "hevc" } else { "ivf" };
            let said = stream_said(&path, format).unwrap();
            assert!(
                !said.contains("Mastering display") && !said.contains("Content light level"),
                "the stream of {name}: {said}"
            );
        }
    }
}
